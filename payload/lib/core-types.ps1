if ($null -eq $utf8NoBom) {
    $utf8NoBom = New-Object System.Text.UTF8Encoding($false)
}

if (-not ("UnityMeshHttpProxyShield" -as [type])) {
    $watcherCs = @'
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Net;
using System.Net.NetworkInformation;
using System.Net.Sockets;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using Microsoft.Win32;

internal sealed class UnityMeshHttpShieldCore {
    private sealed class TcpSession {
        public TcpClient Client;
        public TcpClient Backend;
    }

    private TcpListener _listener;
    private Thread _acceptThread;
    private readonly object _sessLock = new object();
    private readonly HashSet<TcpSession> _sessions = new HashSet<TcpSession>();
    private readonly ManualResetEventSlim _readyGate = new ManualResetEventSlim(false);
    private int _running = 0;
    private int _vpnActive = 0;
    private int _backendReady = 0;
    private int _backendPort;
    private int _listenPort;
    private static int _poolConfigured = 0;

    public UnityMeshHttpShieldCore(int defaultListenPort, int defaultBackendPort) {
        _listenPort = defaultListenPort;
        _backendPort = defaultBackendPort;
    }

    private static void EnsureThreadPool() {
        if (Interlocked.Exchange(ref _poolConfigured, 1) != 0) return;
        try {
            int minW, minIO;
            ThreadPool.GetMinThreads(out minW, out minIO);
            if (minW < 128 || minIO < 64) {
                ThreadPool.SetMinThreads(Math.Max(minW, 128), Math.Max(minIO, 64));
            }
        } catch {}
    }

    public bool IsVpnActive {
        get { return Thread.VolatileRead(ref _vpnActive) != 0; }
    }

    public bool IsBackendReady {
        get { return Thread.VolatileRead(ref _backendReady) != 0; }
    }

    public bool IsListening {
        get { return Thread.VolatileRead(ref _running) != 0 && _listener != null; }
    }

    public int ActiveSessionCount {
        get { lock (_sessLock) { return _sessions.Count; } }
    }

    public void Start(int listenPort, int backendPort) {
        EnsureThreadPool();
        if (Interlocked.Exchange(ref _running, 1) != 0) return;
        _listenPort = listenPort;
        _backendPort = backendPort;
        Interlocked.Exchange(ref _vpnActive, 0);
        Interlocked.Exchange(ref _backendReady, 0);
        try { _readyGate.Reset(); } catch {}
        try {
            _listener = new TcpListener(IPAddress.Loopback, _listenPort);
            _listener.Start(64);
            _acceptThread = new Thread(AcceptLoop);
            _acceptThread.IsBackground = true;
            _acceptThread.Start();
        } catch {
            Interlocked.Exchange(ref _running, 0);
            try { if (_listener != null) _listener.Stop(); } catch {}
            _listener = null;
            throw;
        }
    }

    public void Stop() {
        if (Interlocked.Exchange(ref _running, 0) == 0) return;
        Interlocked.Exchange(ref _vpnActive, 0);
        Interlocked.Exchange(ref _backendReady, 0);
        try { _readyGate.Set(); } catch {}
        try { if (_listener != null) _listener.Stop(); } catch {}
        _listener = null;
        CloseActiveSessions();
    }

    public void SetVpnActive(bool active) {
        if (active) {
            Interlocked.Exchange(ref _vpnActive, 1);
            if (Thread.VolatileRead(ref _backendReady) == 0) {
                try { _readyGate.Reset(); } catch {}
            }
        } else {
            Interlocked.Exchange(ref _vpnActive, 0);
            Interlocked.Exchange(ref _backendReady, 0);
            try { _readyGate.Set(); } catch {}
            CloseActiveSessions();
        }
    }

    public void BeginRecovery() {
        Interlocked.Exchange(ref _backendReady, 0);
        try { _readyGate.Reset(); } catch {}
        CloseActiveSessions();
    }

    public void SetBackendReady(bool ready) {
        if (ready) {
            Interlocked.Exchange(ref _backendReady, 1);
            try { _readyGate.Set(); } catch {}
        } else {
            Interlocked.Exchange(ref _backendReady, 0);
            try { _readyGate.Reset(); } catch {}
        }
    }

    private void CloseActiveSessions() {
        List<TcpSession> snap;
        lock (_sessLock) {
            if (_sessions.Count == 0) return;
            snap = new List<TcpSession>(_sessions);
            _sessions.Clear();
        }
        foreach (TcpSession s in snap) {
            CloseClientQuiet(s.Client);
            CloseClientQuiet(s.Backend);
        }
    }

    private static void CloseClientQuiet(TcpClient c) {
        if (c == null) return;
        try { c.Client.Close(); } catch {}
        try { c.Close(); } catch {}
    }

    private void AcceptLoop() {
        while (Thread.VolatileRead(ref _running) != 0) {
            try {
                TcpListener l = _listener;
                if (l == null) break;
                TcpClient client = l.AcceptTcpClient();
                ThreadPool.QueueUserWorkItem(new WaitCallback(HandleClient), client);
            } catch {
                if (Thread.VolatileRead(ref _running) == 0) break;
                Thread.Sleep(25);
            }
        }
    }

    private void HandleClient(object state) {
        TcpClient client = state as TcpClient;
        if (client == null) return;
        TcpClient backend = null;
        TcpSession sess = new TcpSession { Client = client, Backend = null };
        bool tracked = false;
        try {
            try { client.NoDelay = true; } catch {}

            if (Thread.VolatileRead(ref _vpnActive) == 0 && Thread.VolatileRead(ref _backendReady) == 0) {
                return;
            }

            lock (_sessLock) {
                if (Thread.VolatileRead(ref _running) == 0 || Thread.VolatileRead(ref _vpnActive) == 0) return;
                _sessions.Add(sess);
                tracked = true;
            }

            Stopwatch waitSw = Stopwatch.StartNew();
            while (Thread.VolatileRead(ref _running) != 0 &&
                   Thread.VolatileRead(ref _vpnActive) != 0 &&
                   Thread.VolatileRead(ref _backendReady) == 0 &&
                   waitSw.ElapsedMilliseconds < 10000) {
                try { _readyGate.Wait(200); } catch {}
            }

            if (Thread.VolatileRead(ref _running) == 0 ||
                Thread.VolatileRead(ref _vpnActive) == 0 ||
                Thread.VolatileRead(ref _backendReady) == 0) {
                return;
            }

            for (int attempt = 0; attempt < 5; attempt++) {
                if (Thread.VolatileRead(ref _running) == 0 || Thread.VolatileRead(ref _vpnActive) == 0) return;
                TcpClient b = null;
                try {
                    b = new TcpClient();
                    b.NoDelay = true;
                    b.Connect(IPAddress.Loopback, _backendPort);
                    backend = b;
                    break;
                } catch {
                    CloseClientQuiet(b);
                    Thread.Sleep(80);
                }
            }
            if (backend == null) return;

            lock (_sessLock) {
                if (Thread.VolatileRead(ref _running) == 0 ||
                    Thread.VolatileRead(ref _vpnActive) == 0 ||
                    Thread.VolatileRead(ref _backendReady) == 0) {
                    CloseClientQuiet(backend);
                    backend = null;
                    return;
                }
                sess.Backend = backend;
            }

            NetworkStream cStream = client.GetStream();
            NetworkStream bStream = backend.GetStream();
            ManualResetEventSlim c2bDone = new ManualResetEventSlim(false);
            int remaining = 2;

            ThreadPool.QueueUserWorkItem(delegate(object _) {
                try {
                    byte[] buf = new byte[32768];
                    while (true) {
                        int n = cStream.Read(buf, 0, buf.Length);
                        if (n <= 0) {
                            try { backend.Client.Shutdown(SocketShutdown.Send); } catch {}
                            break;
                        }
                        bStream.Write(buf, 0, n);
                    }
                } catch {
                    CloseClientQuiet(client);
                    CloseClientQuiet(backend);
                } finally {
                    try { c2bDone.Set(); } catch {}
                    if (Interlocked.Decrement(ref remaining) == 0) {
                        try { c2bDone.Dispose(); } catch {}
                    }
                }
            });

            try {
                byte[] buf = new byte[32768];
                while (true) {
                    int n = bStream.Read(buf, 0, buf.Length);
                    if (n <= 0) {
                        try { client.Client.Shutdown(SocketShutdown.Send); } catch {}
                        break;
                    }
                    cStream.Write(buf, 0, n);
                }
            } catch {
                CloseClientQuiet(client);
                CloseClientQuiet(backend);
            }

            try { cStream.ReadTimeout = 1500; } catch {}
            try { c2bDone.Wait(1500); } catch {}
            CloseClientQuiet(client);
            CloseClientQuiet(backend);
            if (Interlocked.Decrement(ref remaining) == 0) {
                try { c2bDone.Dispose(); } catch {}
            }
        } catch {
        } finally {
            if (tracked) {
                lock (_sessLock) { _sessions.Remove(sess); }
            }
            CloseClientQuiet(backend);
            CloseClientQuiet(client);
        }
    }
}

public static class UnityMeshHttpProxyShield {
    private static readonly UnityMeshHttpShieldCore _core = new UnityMeshHttpShieldCore(10813, 10894);

    public static bool IsVpnActive { get { return _core.IsVpnActive; } }
    public static bool IsBackendReady { get { return _core.IsBackendReady; } }
    public static bool IsListening { get { return _core.IsListening; } }
    public static int ActiveSessionCount { get { return _core.ActiveSessionCount; } }
    public static void Start(int listenPort, int backendPort) { _core.Start(listenPort, backendPort); }
    public static void Stop() { _core.Stop(); }
    public static void SetVpnActive(bool active) { _core.SetVpnActive(active); }
    public static void BeginRecovery() { _core.BeginRecovery(); }
    public static void SetBackendReady(bool ready) { _core.SetBackendReady(ready); }
}

public static class UnityMeshAppProxyShield {
    private sealed class PortSlot {
        public int ListenPort;
        public int BackendPort;
        public bool IsSocks;
        public bool StrictVpnOnly;
        public TcpListener Listener;
        public Thread AcceptThread;
        public volatile bool Active;
    }

    private sealed class TcpSession {
        public int ListenPort;
        public TcpClient Client;
        public TcpClient Remote;
    }

    private static readonly object _portLock = new object();
    private static readonly Dictionary<int, PortSlot> _ports = new Dictionary<int, PortSlot>();
    private static readonly object _sessLock = new object();
    private static readonly HashSet<TcpSession> _sessions = new HashSet<TcpSession>();
    private static readonly ManualResetEventSlim _readyGate = new ManualResetEventSlim(false);
    private static readonly Encoding HttpHdrEncoding = Encoding.GetEncoding(28591);
    private static int _running = 1;
    private static int _vpnActive = 0;
    private static int _backendReady = 0;
    private static int _poolConfigured = 0;

    public static bool IsVpnActive {
        get { return Thread.VolatileRead(ref _vpnActive) != 0; }
    }

    public static bool IsBackendReady {
        get { return Thread.VolatileRead(ref _backendReady) != 0; }
    }

    public static int ActiveSessionCount {
        get { lock (_sessLock) { return _sessions.Count; } }
    }

    public static int ListeningPortCount {
        get { lock (_portLock) { return _ports.Count; } }
    }

    public static bool IsPortListening(int port) {
        lock (_portLock) {
            PortSlot slot;
            return _ports.TryGetValue(port, out slot) && slot != null && slot.Active && slot.Listener != null;
        }
    }

    private static void EnsureThreadPool() {
        if (Interlocked.Exchange(ref _poolConfigured, 1) != 0) return;
        try {
            int minW, minIO;
            ThreadPool.GetMinThreads(out minW, out minIO);
            if (minW < 128 || minIO < 64) {
                ThreadPool.SetMinThreads(Math.Max(minW, 128), Math.Max(minIO, 64));
            }
        } catch {}
    }

    public static int SyncPorts(int[] listenPorts, int[] backendPorts, bool[] isSocksFlags) {
        if (listenPorts == null || backendPorts == null || isSocksFlags == null) {
            return ListeningPortCount;
        }
        int len = Math.Min(listenPorts.Length, Math.Min(backendPorts.Length, isSocksFlags.Length));
        return SyncPorts(listenPorts, backendPorts, isSocksFlags, new bool[len]);
    }

    public static int SyncPorts(int[] listenPorts, int[] backendPorts, bool[] isSocksFlags, bool[] strictVpnFlags) {
        EnsureThreadPool();
        if (listenPorts == null || backendPorts == null || isSocksFlags == null) {
            return ListeningPortCount;
        }
        int len = Math.Min(listenPorts.Length, Math.Min(backendPorts.Length, isSocksFlags.Length));
        if (strictVpnFlags != null) {
            len = Math.Min(len, strictVpnFlags.Length);
        }
        List<int> removedPorts = new List<int>();
        lock (_portLock) {
            Interlocked.Exchange(ref _running, 1);
            HashSet<int> desired = new HashSet<int>();
            for (int i = 0; i < len; i++) {
                if (listenPorts[i] > 0 && backendPorts[i] > 0) {
                    desired.Add(listenPorts[i]);
                }
            }

            List<int> currentKeys = new List<int>(_ports.Keys);
            foreach (int existingPort in currentKeys) {
                if (!desired.Contains(existingPort)) {
                    PortSlot oldSlot = _ports[existingPort];
                    oldSlot.Active = false;
                    try { if (oldSlot.Listener != null) oldSlot.Listener.Stop(); } catch {}
                    _ports.Remove(existingPort);
                    removedPorts.Add(existingPort);
                }
            }

            for (int i = 0; i < len; i++) {
                int lp = listenPorts[i];
                int bp = backendPorts[i];
                bool isSocks = isSocksFlags[i];
                bool strictVpn = (strictVpnFlags != null) && strictVpnFlags[i];
                if (lp <= 0 || bp <= 0) continue;

                PortSlot existing;
                if (_ports.TryGetValue(lp, out existing) && existing != null && existing.Active && existing.Listener != null) {
                    existing.BackendPort = bp;
                    existing.IsSocks = isSocks;
                    existing.StrictVpnOnly = strictVpn;
                    continue;
                }

                if (existing != null) {
                    existing.Active = false;
                    try { if (existing.Listener != null) existing.Listener.Stop(); } catch {}
                    _ports.Remove(lp);
                }

                TcpListener listener = null;
                try {
                    listener = new TcpListener(IPAddress.Loopback, lp);
                    listener.Start(128);
                    PortSlot slot = new PortSlot {
                        ListenPort = lp,
                        BackendPort = bp,
                        IsSocks = isSocks,
                        StrictVpnOnly = strictVpn,
                        Listener = listener,
                        Active = true
                    };
                    Thread t = new Thread(new ParameterizedThreadStart(AcceptLoop));
                    t.IsBackground = true;
                    slot.AcceptThread = t;
                    _ports[lp] = slot;
                    t.Start(slot);
                } catch {
                    try { if (listener != null) listener.Stop(); } catch {}
                }
            }
        }

        foreach (int rp in removedPorts) {
            ClosePortSessions(rp);
        }
        return ListeningPortCount;
    }

    public static void Stop() {
        Interlocked.Exchange(ref _running, 0);
        Interlocked.Exchange(ref _vpnActive, 0);
        Interlocked.Exchange(ref _backendReady, 0);
        try { _readyGate.Set(); } catch {}
        List<PortSlot> snap = new List<PortSlot>();
        lock (_portLock) {
            foreach (PortSlot s in _ports.Values) {
                snap.Add(s);
            }
            _ports.Clear();
        }
        foreach (PortSlot s in snap) {
            s.Active = false;
            try { if (s.Listener != null) s.Listener.Stop(); } catch {}
        }
        CloseActiveSessions();
    }

    public static void SetVpnActive(bool active) {
        if (active) {
            Interlocked.Exchange(ref _vpnActive, 1);
            if (Thread.VolatileRead(ref _backendReady) == 0) {
                try { _readyGate.Reset(); } catch {}
            }
        } else {
            Interlocked.Exchange(ref _vpnActive, 0);
            Interlocked.Exchange(ref _backendReady, 0);
            try { _readyGate.Set(); } catch {}
            CloseActiveSessions();
        }
    }

    public static void BeginRecovery() {
        Interlocked.Exchange(ref _backendReady, 0);
        try { _readyGate.Reset(); } catch {}
        CloseActiveSessions();
    }

    public static void SetBackendReady(bool ready) {
        if (ready) {
            Interlocked.Exchange(ref _backendReady, 1);
            try { _readyGate.Set(); } catch {}
        } else {
            Interlocked.Exchange(ref _backendReady, 0);
            try { _readyGate.Reset(); } catch {}
        }
    }

    public static void ClosePortSessions(int listenPort) {
        if (listenPort <= 0) return;
        List<TcpSession> snap = null;
        lock (_sessLock) {
            if (_sessions.Count == 0) return;
            snap = new List<TcpSession>();
            foreach (TcpSession s in _sessions) {
                if (s.ListenPort == listenPort) {
                    snap.Add(s);
                }
            }
            foreach (TcpSession s in snap) {
                _sessions.Remove(s);
            }
        }
        if (snap != null) {
            foreach (TcpSession s in snap) {
                CloseClientQuiet(s.Client);
                CloseClientQuiet(s.Remote);
            }
        }
    }

    private static void CloseActiveSessions() {
        List<TcpSession> snap;
        lock (_sessLock) {
            if (_sessions.Count == 0) return;
            snap = new List<TcpSession>(_sessions);
            _sessions.Clear();
        }
        foreach (TcpSession s in snap) {
            CloseClientQuiet(s.Client);
            CloseClientQuiet(s.Remote);
        }
    }

    private static void CloseClientQuiet(TcpClient c) {
        if (c == null) return;
        try { c.Client.Close(); } catch {}
        try { c.Close(); } catch {}
    }

    private static void AcceptLoop(object state) {
        PortSlot slot = state as PortSlot;
        if (slot == null) return;
        try {
            while (Thread.VolatileRead(ref _running) != 0 && slot.Active) {
                try {
                    TcpListener l = slot.Listener;
                    if (l == null) break;
                    TcpClient client = l.AcceptTcpClient();
                    ThreadPool.QueueUserWorkItem(new WaitCallback(HandleClient), new object[] { slot, client });
                } catch {
                    if (Thread.VolatileRead(ref _running) == 0 || !slot.Active) break;
                    Thread.Sleep(25);
                }
            }
        } finally {
            slot.Active = false;
        }
    }

    private static void HandleClient(object state) {
        object[] args = state as object[];
        if (args == null || args.Length < 2) return;
        PortSlot slot = args[0] as PortSlot;
        TcpClient client = args[1] as TcpClient;
        if (slot == null || client == null) return;

        TcpSession sess = new TcpSession { ListenPort = slot.ListenPort, Client = client, Remote = null };
        bool tracked = false;
        try {
            try { client.NoDelay = true; } catch {}
            lock (_sessLock) {
                if (Thread.VolatileRead(ref _running) == 0 || !slot.Active) return;
                _sessions.Add(sess);
                tracked = true;
            }

            if (Thread.VolatileRead(ref _vpnActive) != 0) {
                Stopwatch waitSw = Stopwatch.StartNew();
                while (Thread.VolatileRead(ref _running) != 0 &&
                       slot.Active &&
                       Thread.VolatileRead(ref _vpnActive) != 0 &&
                       Thread.VolatileRead(ref _backendReady) == 0 &&
                       waitSw.ElapsedMilliseconds < 10000) {
                    try { _readyGate.Wait(200); } catch {}
                }
                if (Thread.VolatileRead(ref _running) == 0 || !slot.Active) return;

                if (Thread.VolatileRead(ref _vpnActive) != 0) {
                    if (Thread.VolatileRead(ref _backendReady) == 0) return;
                    HandleVpnBackend(slot, client, sess);
                    return;
                }
            }

            if (slot.StrictVpnOnly) {
                return;
            }

            if (slot.IsSocks) {
                HandleDirectSocks5(slot, client, sess);
            } else {
                HandleDirectHttp(slot, client, sess);
            }
        } catch {
        } finally {
            if (tracked) {
                lock (_sessLock) { _sessions.Remove(sess); }
            }
            CloseClientQuiet(sess.Remote);
            CloseClientQuiet(client);
        }
    }

    private static void HandleVpnBackend(PortSlot slot, TcpClient client, TcpSession sess) {
        TcpClient backend = null;
        try {
            int bp = Thread.VolatileRead(ref slot.BackendPort);
            for (int attempt = 0; attempt < 5; attempt++) {
                if (Thread.VolatileRead(ref _running) == 0 || !slot.Active || Thread.VolatileRead(ref _vpnActive) == 0) return;
                TcpClient b = null;
                try {
                    b = new TcpClient();
                    b.NoDelay = true;
                    b.Connect(IPAddress.Loopback, bp);
                    backend = b;
                    break;
                } catch {
                    CloseClientQuiet(b);
                    Thread.Sleep(80);
                }
            }
            if (backend == null) return;

            lock (_sessLock) {
                if (Thread.VolatileRead(ref _running) == 0 ||
                    !slot.Active ||
                    Thread.VolatileRead(ref _vpnActive) == 0 ||
                    Thread.VolatileRead(ref _backendReady) == 0) {
                    CloseClientQuiet(backend);
                    backend = null;
                    return;
                }
                sess.Remote = backend;
            }
            PumpBidirectional(client, backend);
        } finally {
            CloseClientQuiet(backend);
        }
    }

    private static bool ReadExact(Stream s, byte[] buf, int offset, int count) {
        int got = 0;
        while (got < count) {
            int n = s.Read(buf, offset + got, count - got);
            if (n <= 0) return false;
            got += n;
        }
        return true;
    }

    private static TcpClient ConnectDirect(string host, int port, int totalTimeoutMs) {
        if (string.IsNullOrWhiteSpace(host) || port <= 0 || port > 65535) return null;
        string cleanHost = host.Trim();
        if (cleanHost.StartsWith("[") && cleanHost.EndsWith("]") && cleanHost.Length > 2) {
            cleanHost = cleanHost.Substring(1, cleanHost.Length - 2);
        }

        Stopwatch totalSw = Stopwatch.StartNew();
        List<IPAddress> candidates = new List<IPAddress>();
        IPAddress literalIp;
        if (IPAddress.TryParse(cleanHost, out literalIp)) {
            candidates.Add(literalIp);
        } else {
            IPAddress[] all = null;
            IAsyncResult dnsIar = null;
            try {
                dnsIar = Dns.BeginGetHostAddresses(cleanHost, null, null);
                while (!dnsIar.IsCompleted) {
                    if (Thread.VolatileRead(ref _running) == 0 || Thread.VolatileRead(ref _vpnActive) != 0) return null;
                    int remDns = totalTimeoutMs - (int)totalSw.ElapsedMilliseconds;
                    if (remDns <= 0) return null;
                    try { dnsIar.AsyncWaitHandle.WaitOne(Math.Min(100, remDns)); } catch { break; }
                }
                if (dnsIar.IsCompleted) {
                    all = Dns.EndGetHostAddresses(dnsIar);
                }
            } catch {
                return null;
            } finally {
                if (dnsIar != null) {
                    try { dnsIar.AsyncWaitHandle.Close(); } catch {}
                }
            }
            if (all == null || all.Length == 0) return null;
            for (int i = 0; i < all.Length && candidates.Count < 4; i++) {
                if (all[i].AddressFamily == AddressFamily.InterNetwork) {
                    candidates.Add(all[i]);
                }
            }
            for (int i = 0; i < all.Length && candidates.Count < 4; i++) {
                if (all[i].AddressFamily == AddressFamily.InterNetworkV6) {
                    candidates.Add(all[i]);
                }
            }
        }
        if (candidates.Count == 0) return null;

        for (int idx = 0; idx < candidates.Count; idx++) {
            if (Thread.VolatileRead(ref _running) == 0 || Thread.VolatileRead(ref _vpnActive) != 0) return null;
            int remMs = totalTimeoutMs - (int)totalSw.ElapsedMilliseconds;
            if (remMs <= 0) break;

            int attemptBudget = (candidates.Count > 1 && idx < candidates.Count - 1) ? Math.Min(remMs, 3500) : remMs;
            IPAddress ip = candidates[idx];
            TcpClient tcp = null;
            IAsyncResult iar = null;
            try {
                tcp = new TcpClient(ip.AddressFamily);
                try { tcp.NoDelay = true; } catch {}
                iar = tcp.BeginConnect(ip, port, null, null);
                Stopwatch attSw = Stopwatch.StartNew();
                while (!iar.IsCompleted) {
                    if (Thread.VolatileRead(ref _running) == 0 || Thread.VolatileRead(ref _vpnActive) != 0) {
                        CloseClientQuiet(tcp);
                        return null;
                    }
                    int left = attemptBudget - (int)attSw.ElapsedMilliseconds;
                    if (left <= 0) break;
                    try { iar.AsyncWaitHandle.WaitOne(Math.Min(120, left)); } catch { break; }
                }
                if (iar.IsCompleted) {
                    tcp.EndConnect(iar);
                    if (Thread.VolatileRead(ref _running) == 0 || Thread.VolatileRead(ref _vpnActive) != 0) {
                        CloseClientQuiet(tcp);
                        return null;
                    }
                    return tcp;
                }
                CloseClientQuiet(tcp);
            } catch {
                CloseClientQuiet(tcp);
            } finally {
                if (iar != null) {
                    try { iar.AsyncWaitHandle.Close(); } catch {}
                }
            }
        }
        return null;
    }

    private static void HandleDirectSocks5(PortSlot slot, TcpClient client, TcpSession sess) {
        TcpClient remote = null;
        try {
            NetworkStream cStream = client.GetStream();
            cStream.ReadTimeout = 15000;

            byte[] hdr2 = new byte[2];
            if (!ReadExact(cStream, hdr2, 0, 2) || hdr2[0] != 0x05 || hdr2[1] == 0) return;
            byte[] methods = new byte[hdr2[1]];
            if (!ReadExact(cStream, methods, 0, methods.Length)) return;
            cStream.Write(new byte[] { 0x05, 0x00 }, 0, 2);

            byte[] req = new byte[4];
            if (!ReadExact(cStream, req, 0, 4) || req[0] != 0x05) return;
            byte cmd = req[1];
            byte atyp = req[3];

            string destHost = null;
            if (atyp == 0x01) {
                byte[] addr4 = new byte[4];
                if (!ReadExact(cStream, addr4, 0, 4)) return;
                destHost = (new IPAddress(addr4)).ToString();
            } else if (atyp == 0x03) {
                byte[] lenBuf = new byte[1];
                if (!ReadExact(cStream, lenBuf, 0, 1)) return;
                int dLen = lenBuf[0];
                if (dLen <= 0) return;
                byte[] domBytes = new byte[dLen];
                if (!ReadExact(cStream, domBytes, 0, dLen)) return;
                destHost = Encoding.UTF8.GetString(domBytes);
            } else if (atyp == 0x04) {
                byte[] addr16 = new byte[16];
                if (!ReadExact(cStream, addr16, 0, 16)) return;
                destHost = (new IPAddress(addr16)).ToString();
            } else {
                try { cStream.Write(new byte[] { 0x05, 0x08, 0x00, 0x01, 0, 0, 0, 0, 0, 0 }, 0, 10); } catch {}
                return;
            }

            byte[] portBuf = new byte[2];
            if (!ReadExact(cStream, portBuf, 0, 2)) return;
            int destPort = ((int)portBuf[0] << 8) | (int)portBuf[1];

            if (cmd != 0x01) {
                try { cStream.Write(new byte[] { 0x05, 0x07, 0x00, 0x01, 0, 0, 0, 0, 0, 0 }, 0, 10); } catch {}
                return;
            }

            remote = ConnectDirect(destHost, destPort, 10000);
            if (remote == null) {
                try { cStream.Write(new byte[] { 0x05, 0x05, 0x00, 0x01, 0, 0, 0, 0, 0, 0 }, 0, 10); } catch {}
                return;
            }

            lock (_sessLock) {
                if (Thread.VolatileRead(ref _running) == 0 ||
                    !slot.Active ||
                    Thread.VolatileRead(ref _vpnActive) != 0) {
                    try { cStream.Write(new byte[] { 0x05, 0x01, 0x00, 0x01, 0, 0, 0, 0, 0, 0 }, 0, 10); } catch {}
                    CloseClientQuiet(remote);
                    remote = null;
                    return;
                }
                sess.Remote = remote;
            }

            cStream.Write(new byte[] { 0x05, 0x00, 0x00, 0x01, 0, 0, 0, 0, 0, 0 }, 0, 10);
            cStream.ReadTimeout = Timeout.Infinite;
            PumpBidirectional(client, remote);
        } finally {
            CloseClientQuiet(remote);
        }
    }

    private static bool TryParseHostPort(string input, int defaultPort, out string host, out int port) {
        host = null;
        port = defaultPort;
        if (string.IsNullOrWhiteSpace(input)) return false;
        string s = input.Trim();
        if (s.StartsWith("[")) {
            int rb = s.IndexOf(']');
            if (rb <= 1) return false;
            host = s.Substring(1, rb - 1);
            if (rb + 1 < s.Length) {
                if (s[rb + 1] != ':') return false;
                int p;
                if (!int.TryParse(s.Substring(rb + 2), out p) || p <= 0 || p > 65535) return false;
                port = p;
            }
            return !string.IsNullOrWhiteSpace(host);
        }
        int colon = s.LastIndexOf(':');
        if (colon > 0 && s.IndexOf(':') == colon) {
            int p;
            if (!int.TryParse(s.Substring(colon + 1), out p) || p <= 0 || p > 65535) return false;
            host = s.Substring(0, colon);
            port = p;
            return !string.IsNullOrWhiteSpace(host);
        }
        host = s;
        return !string.IsNullOrWhiteSpace(host);
    }

    private static int FindHeaderEnd(byte[] buf, int len) {
        for (int i = 3; i < len; i++) {
            if (buf[i - 3] == 13 && buf[i - 2] == 10 && buf[i - 1] == 13 && buf[i] == 10) {
                return i + 1;
            }
        }
        return -1;
    }

    private static void SendHttpError(NetworkStream cStream, string statusLine) {
        try {
            byte[] b = HttpHdrEncoding.GetBytes(statusLine + "\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            cStream.Write(b, 0, b.Length);
        } catch {}
    }

    private static void HandleDirectHttp(PortSlot slot, TcpClient client, TcpSession sess) {
        TcpClient remote = null;
        try {
            NetworkStream cStream = client.GetStream();
            cStream.ReadTimeout = 15000;

            byte[] buf = new byte[65536];
            int totalRead = 0;
            int hdrEnd = -1;
            while (totalRead < buf.Length) {
                int n = cStream.Read(buf, totalRead, buf.Length - totalRead);
                if (n <= 0) return;
                totalRead += n;
                hdrEnd = FindHeaderEnd(buf, totalRead);
                if (hdrEnd > 0) break;
            }
            if (hdrEnd <= 4) return;

            string rawHeader = HttpHdrEncoding.GetString(buf, 0, hdrEnd - 4);
            string[] lines = rawHeader.Split(new string[] { "\r\n" }, StringSplitOptions.None);
            if (lines.Length == 0) return;

            string[] reqParts = lines[0].Split(new char[] { ' ' }, StringSplitOptions.RemoveEmptyEntries);
            if (reqParts.Length < 2) {
                SendHttpError(cStream, "HTTP/1.1 400 Bad Request");
                return;
            }
            string method = reqParts[0].Trim();
            string target = reqParts[1].Trim();
            string httpVer = (reqParts.Length >= 3 && reqParts[2].StartsWith("HTTP/1.0", StringComparison.OrdinalIgnoreCase)) ? "HTTP/1.0" : "HTTP/1.1";
            int extraLen = totalRead - hdrEnd;

            if (string.Equals(method, "CONNECT", StringComparison.OrdinalIgnoreCase)) {
                string destHost;
                int destPort;
                if (!TryParseHostPort(target, 443, out destHost, out destPort)) {
                    SendHttpError(cStream, "HTTP/1.1 400 Bad Request");
                    return;
                }
                remote = ConnectDirect(destHost, destPort, 10000);
                if (remote == null) {
                    SendHttpError(cStream, "HTTP/1.1 502 Bad Gateway");
                    return;
                }
                lock (_sessLock) {
                    if (Thread.VolatileRead(ref _running) == 0 ||
                        !slot.Active ||
                        Thread.VolatileRead(ref _vpnActive) != 0) {
                        CloseClientQuiet(remote);
                        remote = null;
                        return;
                    }
                    sess.Remote = remote;
                }
                byte[] okResp = HttpHdrEncoding.GetBytes("HTTP/1.1 200 Connection Established\r\n\r\n");
                cStream.Write(okResp, 0, okResp.Length);
                if (extraLen > 0) {
                    remote.GetStream().Write(buf, hdrEnd, extraLen);
                }
                cStream.ReadTimeout = Timeout.Infinite;
                PumpBidirectional(client, remote);
                return;
            }

            if (target.StartsWith("https://", StringComparison.OrdinalIgnoreCase)) {
                SendHttpError(cStream, "HTTP/1.1 501 Not Implemented");
                return;
            }

            string hostHdr = null;
            bool hasUpgrade = false;
            for (int i = 1; i < lines.Length; i++) {
                if (lines[i].StartsWith("Host:", StringComparison.OrdinalIgnoreCase)) {
                    hostHdr = lines[i].Substring(5).Trim();
                } else if (lines[i].StartsWith("Upgrade:", StringComparison.OrdinalIgnoreCase)) {
                    hasUpgrade = true;
                }
            }

            string httpHost = null;
            int httpPort = 80;
            string pathAndQuery = target;
            if (target.StartsWith("http://", StringComparison.OrdinalIgnoreCase)) {
                try {
                    Uri u = new Uri(target, UriKind.Absolute);
                    httpHost = u.DnsSafeHost;
                    httpPort = u.Port;
                    pathAndQuery = u.PathAndQuery;
                    if (string.IsNullOrEmpty(pathAndQuery)) pathAndQuery = "/";
                } catch {
                    SendHttpError(cStream, "HTTP/1.1 400 Bad Request");
                    return;
                }
            } else if (!TryParseHostPort(hostHdr, 80, out httpHost, out httpPort)) {
                SendHttpError(cStream, "HTTP/1.1 400 Bad Request");
                return;
            }

            remote = ConnectDirect(httpHost, httpPort, 10000);
            if (remote == null) {
                SendHttpError(cStream, "HTTP/1.1 502 Bad Gateway");
                return;
            }

            StringBuilder sb = new StringBuilder();
            sb.Append(method).Append(" ").Append(pathAndQuery).Append(" ").Append(httpVer).Append("\r\n");
            bool sawHost = false;
            for (int i = 1; i < lines.Length; i++) {
                string ln = lines[i];
                if (string.IsNullOrEmpty(ln)) continue;
                if (ln.StartsWith("Proxy-Connection:", StringComparison.OrdinalIgnoreCase)) {
                    continue;
                }
                if (!hasUpgrade && ln.StartsWith("Connection:", StringComparison.OrdinalIgnoreCase)) {
                    continue;
                }
                if (ln.StartsWith("Host:", StringComparison.OrdinalIgnoreCase)) sawHost = true;
                sb.Append(ln).Append("\r\n");
            }
            if (!sawHost) {
                string hostFmt = httpHost.Contains(":") ? ("[" + httpHost + "]") : httpHost;
                string hostLine = (httpPort == 80) ? hostFmt : (hostFmt + ":" + httpPort);
                sb.Append("Host: ").Append(hostLine).Append("\r\n");
            }
            if (!hasUpgrade) {
                sb.Append("Connection: close\r\n");
            }
            sb.Append("\r\n");
            byte[] forwardHdr = HttpHdrEncoding.GetBytes(sb.ToString());

            lock (_sessLock) {
                if (Thread.VolatileRead(ref _running) == 0 ||
                    !slot.Active ||
                    Thread.VolatileRead(ref _vpnActive) != 0) {
                    CloseClientQuiet(remote);
                    remote = null;
                    return;
                }
                sess.Remote = remote;
            }

            NetworkStream rStream = remote.GetStream();
            rStream.Write(forwardHdr, 0, forwardHdr.Length);
            if (extraLen > 0) {
                rStream.Write(buf, hdrEnd, extraLen);
            }

            if (hasUpgrade) {
                cStream.ReadTimeout = Timeout.Infinite;
                PumpBidirectional(client, remote);
                return;
            }

            cStream.ReadTimeout = Timeout.Infinite;
            PumpState ps = StartC2RPump(client, remote, cStream, rStream);
            try {
                rStream.ReadTimeout = 15000;
                byte[] rBuf = new byte[65536];
                int rTotal = 0;
                int rHdrEnd = -1;
                while (rTotal < rBuf.Length) {
                    int n = rStream.Read(rBuf, rTotal, rBuf.Length - rTotal);
                    if (n <= 0) break;
                    rTotal += n;
                    rHdrEnd = FindHeaderEnd(rBuf, rTotal);
                    if (rHdrEnd > 0) break;
                }
                rStream.ReadTimeout = Timeout.Infinite;
                if (rHdrEnd > 4) {
                    string rawResp = HttpHdrEncoding.GetString(rBuf, 0, rHdrEnd - 4);
                    string[] rLines = rawResp.Split(new string[] { "\r\n" }, StringSplitOptions.None);
                    bool is101 = (rLines.Length > 0 && rLines[0].IndexOf(" 101 ", StringComparison.Ordinal) >= 0);
                    if (!is101) {
                        StringBuilder rsb = new StringBuilder();
                        rsb.Append(rLines[0]).Append("\r\n");
                        for (int i = 1; i < rLines.Length; i++) {
                            string rln = rLines[i];
                            if (string.IsNullOrEmpty(rln)) continue;
                            if (rln.StartsWith("Connection:", StringComparison.OrdinalIgnoreCase) ||
                                rln.StartsWith("Proxy-Connection:", StringComparison.OrdinalIgnoreCase) ||
                                rln.StartsWith("Keep-Alive:", StringComparison.OrdinalIgnoreCase)) {
                                continue;
                            }
                            rsb.Append(rln).Append("\r\n");
                        }
                        rsb.Append("Connection: close\r\n\r\n");
                        byte[] outHdr = HttpHdrEncoding.GetBytes(rsb.ToString());
                        cStream.Write(outHdr, 0, outHdr.Length);
                        int remBody = rTotal - rHdrEnd;
                        if (remBody > 0) {
                            cStream.Write(rBuf, rHdrEnd, remBody);
                        }
                    } else {
                        cStream.Write(rBuf, 0, rTotal);
                    }
                } else if (rTotal > 0) {
                    cStream.Write(rBuf, 0, rTotal);
                } else {
                    try { client.Client.Shutdown(SocketShutdown.Send); } catch {}
                    WaitAndCleanupPump(ps, client, remote, cStream);
                    return;
                }
            } catch {
                CloseClientQuiet(client);
                CloseClientQuiet(remote);
                WaitAndCleanupPump(ps, client, remote, cStream);
                return;
            }
            FinishR2C(ps, client, remote, cStream, rStream);
        } finally {
            CloseClientQuiet(remote);
        }
    }

    private sealed class PumpState {
        public ManualResetEventSlim Done;
        public int Remaining;
    }

    private static PumpState StartC2RPump(TcpClient client, TcpClient remote, NetworkStream cStream, NetworkStream rStream) {
        PumpState ps = new PumpState {
            Done = new ManualResetEventSlim(false),
            Remaining = 2
        };
        ThreadPool.QueueUserWorkItem(delegate(object _) {
            try {
                byte[] buf = new byte[32768];
                while (true) {
                    int n = cStream.Read(buf, 0, buf.Length);
                    if (n <= 0) {
                        try { remote.Client.Shutdown(SocketShutdown.Send); } catch {}
                        break;
                    }
                    rStream.Write(buf, 0, n);
                }
            } catch {
                CloseClientQuiet(client);
                CloseClientQuiet(remote);
            } finally {
                try { ps.Done.Set(); } catch {}
                if (Interlocked.Decrement(ref ps.Remaining) == 0) {
                    try { ps.Done.Dispose(); } catch {}
                }
            }
        });
        return ps;
    }

    private static void WaitAndCleanupPump(PumpState ps, TcpClient client, TcpClient remote, NetworkStream cStream) {
        try { cStream.ReadTimeout = 1500; } catch {}
        try { ps.Done.Wait(1500); } catch {}
        CloseClientQuiet(client);
        CloseClientQuiet(remote);
        if (Interlocked.Decrement(ref ps.Remaining) == 0) {
            try { ps.Done.Dispose(); } catch {}
        }
    }

    private static void FinishR2C(PumpState ps, TcpClient client, TcpClient remote, NetworkStream cStream, NetworkStream rStream) {
        try {
            byte[] buf = new byte[32768];
            while (true) {
                int n = rStream.Read(buf, 0, buf.Length);
                if (n <= 0) {
                    try { client.Client.Shutdown(SocketShutdown.Send); } catch {}
                    break;
                }
                cStream.Write(buf, 0, n);
            }
        } catch {
            CloseClientQuiet(client);
            CloseClientQuiet(remote);
        }
        WaitAndCleanupPump(ps, client, remote, cStream);
    }

    private static void PumpBidirectional(TcpClient client, TcpClient remote) {
        NetworkStream cStream = client.GetStream();
        NetworkStream rStream = remote.GetStream();
        PumpState ps = StartC2RPump(client, remote, cStream, rStream);
        FinishR2C(ps, client, remote, cStream, rStream);
    }
}

public static class UnityMeshNetWatcher {
    [DllImport("kernel32.dll")]
    public static extern bool QueryUnbiasedInterruptTime(out ulong UnbiasedTime);

    private static int _started = 0;
    private static int _wakePending = 0;
    private static int _netPending = 0;
    private static long _lastNetTicks = 0;

    private static void OnPowerMode(object s, PowerModeChangedEventArgs e) {
        if (e.Mode == PowerModes.Resume) {
            Interlocked.Exchange(ref _wakePending, 1);
        }
    }
    private static void OnNetChanged(object s, EventArgs e) {
        Interlocked.Exchange(ref _lastNetTicks, DateTime.UtcNow.Ticks);
        Interlocked.Exchange(ref _netPending, 1);
    }
    private static void OnAvailChanged(object s, NetworkAvailabilityEventArgs e) {
        Interlocked.Exchange(ref _lastNetTicks, DateTime.UtcNow.Ticks);
        Interlocked.Exchange(ref _netPending, 1);
    }
    public static double GetUnbiasedSeconds() {
        try {
            ulong t = 0;
            if (QueryUnbiasedInterruptTime(out t)) {
                return ((double)t / 10000000.0);
            }
        } catch {}
        return -1.0;
    }
    public static void Start() {
        if (Interlocked.Exchange(ref _started, 1) != 0) return;
        try { SystemEvents.PowerModeChanged += OnPowerMode; } catch {}
        try { NetworkChange.NetworkAddressChanged += OnNetChanged; } catch {}
        try { NetworkChange.NetworkAvailabilityChanged += OnAvailChanged; } catch {}
    }
    public static void Stop() {
        if (Interlocked.Exchange(ref _started, 0) == 0) return;
        try { SystemEvents.PowerModeChanged -= OnPowerMode; } catch {}
        try { NetworkChange.NetworkAddressChanged -= OnNetChanged; } catch {}
        try { NetworkChange.NetworkAvailabilityChanged -= OnAvailChanged; } catch {}
    }
    public static bool ConsumeWake() {
        return Interlocked.Exchange(ref _wakePending, 0) != 0;
    }
    public static bool ConsumeNetChange(int debounceMs) {
        if (Volatile.Read(ref _netPending) == 0) return false;
        long last = Interlocked.Read(ref _lastNetTicks);
        if ((DateTime.UtcNow.Ticks - last) < ((long)debounceMs * 10000L)) return false;
        return Interlocked.Exchange(ref _netPending, 0) != 0;
    }
}
'@
    try {
        Add-Type -TypeDefinition $watcherCs -Language CSharp -ErrorAction Stop
    } catch {
        Write-DaemonLog "WARNING: UnityMeshHttpProxyShield/NetWatcher compile failed: $_"
    }
}
function Get-UnbiasedSeconds {
    try {
        return [UnityMeshNetWatcher]::GetUnbiasedSeconds()
    } catch {}
    return -1.0
}

if (-not ("UnityMeshFastProber" -as [type])) {
    $proberCs = @'
using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Net;
using System.Net.NetworkInformation;
using System.Net.Sockets;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

public static class UnityMeshFastProber {
    [DllImport("iphlpapi.dll", SetLastError = true)]
    private static extern uint GetIpForwardTable(IntPtr pIpForwardTable, ref int pdwSize, bool bOrder);

    public static Dictionary<int, int> GetDefaultIpv4RouteMetrics() {
        Dictionary<int, int> res = new Dictionary<int, int>();
        int size = 0;
        uint rc = GetIpForwardTable(IntPtr.Zero, ref size, false);
        if (rc != 122 && rc != 0) return res;
        if (size < 4 || size > 4 * 1024 * 1024) return res;
        IntPtr buf = IntPtr.Zero;
        try {
            buf = Marshal.AllocHGlobal(size);
            rc = GetIpForwardTable(buf, ref size, false);
            if (rc == 122 && size >= 4 && size <= 4 * 1024 * 1024) {
                Marshal.FreeHGlobal(buf);
                buf = Marshal.AllocHGlobal(size);
                rc = GetIpForwardTable(buf, ref size, false);
            }
            if (rc != 0) return res;
            int count = Marshal.ReadInt32(buf, 0);
            if (count < 0) count = 0;
            int maxRows = (size - 4) / 56;
            if (count > maxRows) count = maxRows;
            for (int i = 0; i < count; i++) {
                int off = 4 + i * 56;
                int dest = Marshal.ReadInt32(buf, off);
                int mask = Marshal.ReadInt32(buf, off + 4);
                if (dest != 0 || mask != 0) continue;
                int ifIdx = Marshal.ReadInt32(buf, off + 16);
                int met1 = Marshal.ReadInt32(buf, off + 36);
                if (met1 < 0) met1 = 100000;
                int prev;
                if (!res.TryGetValue(ifIdx, out prev) || met1 < prev) {
                    res[ifIdx] = met1;
                }
            }
        } catch {
        } finally {
            if (buf != IntPtr.Zero) {
                try { Marshal.FreeHGlobal(buf); } catch {}
            }
        }
        return res;
    }
    public static int[] FindFreeLoopbackPorts(int count, int minPort, int maxPort) {
        if (count <= 0) return new int[0];
        if (minPort < 1024) minPort = 1024;
        if (maxPort > 65535) maxPort = 65535;
        if (minPort > maxPort) return new int[0];

        HashSet<int> used = new HashSet<int>();
        try {
            IPEndPoint[] eps = IPGlobalProperties.GetIPGlobalProperties().GetActiveTcpListeners();
            if (eps != null) {
                for (int i = 0; i < eps.Length; i++) {
                    used.Add(eps[i].Port);
                }
            }
        } catch {}

        List<int> found = new List<int>(count);
        for (int p = minPort; p <= maxPort && found.Count < count; p++) {
            if (used.Contains(p)) continue;
            TcpListener listener = null;
            try {
                listener = new TcpListener(IPAddress.Loopback, p);
                listener.Start();
                listener.Stop();
                found.Add(p);
                used.Add(p);
            } catch {
            } finally {
                if (listener != null) {
                    try { listener.Stop(); } catch {}
                }
            }
        }
        return found.ToArray();
    }

    private static bool ReadExact(NetworkStream ns, byte[] buf, int count) {
        int off = 0;
        while (off < count) {
            int n = ns.Read(buf, off, count - off);
            if (n <= 0) return false;
            off += n;
        }
        return true;
    }

    private static int ProbeSingleTcpDirect(string host, int port, int timeoutMs, ConcurrentDictionary<string, IPAddress> dnsCache) {
        IPAddress ip = null;
        if (!IPAddress.TryParse(host, out ip)) {
            if (!dnsCache.TryGetValue(host, out ip)) {
                IAsyncResult dnsIar = null;
                IPAddress resolved = null;
                try {
                    dnsIar = Dns.BeginGetHostAddresses(host, null, null);
                    if (dnsIar.AsyncWaitHandle.WaitOne(timeoutMs)) {
                        IPAddress[] addrs = Dns.EndGetHostAddresses(dnsIar);
                        if (addrs != null) {
                            for (int i = 0; i < addrs.Length; i++) {
                                if (addrs[i].AddressFamily == AddressFamily.InterNetwork) {
                                    resolved = addrs[i];
                                    break;
                                }
                            }
                            if (resolved == null) {
                                for (int i = 0; i < addrs.Length; i++) {
                                    if (addrs[i].AddressFamily == AddressFamily.InterNetworkV6) {
                                        resolved = addrs[i];
                                        break;
                                    }
                                }
                            }
                        }
                    }
                } catch {
                    resolved = null;
                } finally {
                    if (dnsIar != null) {
                        try { dnsIar.AsyncWaitHandle.Close(); } catch {}
                    }
                }
                if (resolved == null) {
                    dnsCache.TryAdd(host, IPAddress.None);
                    return -1;
                }
                dnsCache.TryAdd(host, resolved);
                ip = resolved;
            }
            if (ip == null || IPAddress.None.Equals(ip)) return -1;
        }

        TcpClient tcp = null;
        IAsyncResult iar = null;
        try {
            tcp = new TcpClient(ip.AddressFamily);
            try { tcp.NoDelay = true; } catch {}
            Stopwatch sw = Stopwatch.StartNew();
            iar = tcp.BeginConnect(ip, port, null, null);
            if (iar.AsyncWaitHandle.WaitOne(timeoutMs)) {
                tcp.EndConnect(iar);
                sw.Stop();
                return Math.Max(1, (int)sw.ElapsedMilliseconds);
            }
            return -1;
        } catch {
            return -1;
        } finally {
            if (iar != null) {
                try { iar.AsyncWaitHandle.Close(); } catch {}
            }
            if (tcp != null) {
                try { tcp.Close(); } catch {}
            }
        }
    }

    private static int ProbeSingleTcpSocks5(string host, int port, int timeoutMs, int socksPort) {
        TcpClient tcp = null;
        IAsyncResult iar = null;
        NetworkStream ns = null;
        try {
            tcp = new TcpClient(AddressFamily.InterNetwork);
            try { tcp.NoDelay = true; } catch {}
            tcp.ReceiveTimeout = timeoutMs;
            tcp.SendTimeout = timeoutMs;
            iar = tcp.BeginConnect(IPAddress.Loopback, socksPort, null, null);
            if (!iar.AsyncWaitHandle.WaitOne(timeoutMs)) return -1;
            tcp.EndConnect(iar);

            ns = tcp.GetStream();
            byte[] greet = new byte[] { 0x05, 0x01, 0x00 };
            ns.Write(greet, 0, 3);
            byte[] greetResp = new byte[2];
            if (!ReadExact(ns, greetResp, 2)) return -1;
            if (greetResp[0] != 0x05 || greetResp[1] != 0x00) return -1;

            byte[] req;
            IPAddress literalIp;
            if (IPAddress.TryParse(host, out literalIp)) {
                byte[] addrBytes = literalIp.GetAddressBytes();
                byte atyp = (literalIp.AddressFamily == AddressFamily.InterNetworkV6) ? (byte)0x04 : (byte)0x01;
                req = new byte[4 + addrBytes.Length + 2];
                req[0] = 0x05;
                req[1] = 0x01;
                req[2] = 0x00;
                req[3] = atyp;
                Buffer.BlockCopy(addrBytes, 0, req, 4, addrBytes.Length);
                req[4 + addrBytes.Length] = (byte)((port >> 8) & 0xFF);
                req[5 + addrBytes.Length] = (byte)(port & 0xFF);
            } else {
                byte[] hostBytes = Encoding.UTF8.GetBytes(host);
                if (hostBytes.Length == 0 || hostBytes.Length > 255) return -1;
                req = new byte[4 + 1 + hostBytes.Length + 2];
                req[0] = 0x05;
                req[1] = 0x01;
                req[2] = 0x00;
                req[3] = 0x03;
                req[4] = (byte)hostBytes.Length;
                Buffer.BlockCopy(hostBytes, 0, req, 5, hostBytes.Length);
                req[5 + hostBytes.Length] = (byte)((port >> 8) & 0xFF);
                req[6 + hostBytes.Length] = (byte)(port & 0xFF);
            }

            Stopwatch sw = Stopwatch.StartNew();
            ns.Write(req, 0, req.Length);
            byte[] repHdr = new byte[4];
            if (!ReadExact(ns, repHdr, 4)) return -1;
            if (repHdr[0] != 0x05 || repHdr[1] != 0x00) return -1;

            byte[] drain = new byte[260];
            if (repHdr[3] == 0x01) {
                if (!ReadExact(ns, drain, 6)) return -1;
            } else if (repHdr[3] == 0x04) {
                if (!ReadExact(ns, drain, 18)) return -1;
            } else if (repHdr[3] == 0x03) {
                if (!ReadExact(ns, drain, 1)) return -1;
                int domLen = drain[0];
                if (!ReadExact(ns, drain, domLen + 2)) return -1;
            } else {
                return -1;
            }
            sw.Stop();
            return Math.Max(1, (int)sw.ElapsedMilliseconds);
        } catch {
            return -1;
        } finally {
            if (ns != null) {
                try { ns.Close(); } catch {}
            }
            if (iar != null) {
                try { iar.AsyncWaitHandle.Close(); } catch {}
            }
            if (tcp != null) {
                try { tcp.Close(); } catch {}
            }
        }
    }

    public static int[] ProbeTcpBatch(string[] hosts, int[] ports, int timeoutMs, int socksPort) {
        if (hosts == null || ports == null || hosts.Length == 0) return new int[0];
        if (timeoutMs < 100) timeoutMs = 100;
        int count = hosts.Length;
        int[] results = new int[count];
        for (int i = 0; i < count; i++) results[i] = -1;

        ConcurrentDictionary<string, IPAddress> dnsCache = new ConcurrentDictionary<string, IPAddress>(StringComparer.OrdinalIgnoreCase);
        SemaphoreSlim sem = new SemaphoreSlim(32);
        CountdownEvent cde = new CountdownEvent(count);
        try {
            for (int i = 0; i < count; i++) {
                int idx = i;
                ThreadPool.QueueUserWorkItem(delegate(object _) {
                    bool acquired = false;
                    try {
                        sem.Wait();
                        acquired = true;
                        string rawHost = hosts[idx];
                        int port = (idx < ports.Length) ? ports[idx] : 0;
                        if (!string.IsNullOrWhiteSpace(rawHost) && port > 0 && port <= 65535) {
                            string host = rawHost.Trim();
                            if (host.StartsWith("[") && host.EndsWith("]") && host.Length > 2) {
                                host = host.Substring(1, host.Length - 2);
                            }
                            if (socksPort > 0) {
                                results[idx] = ProbeSingleTcpSocks5(host, port, timeoutMs, socksPort);
                            } else {
                                results[idx] = ProbeSingleTcpDirect(host, port, timeoutMs, dnsCache);
                            }
                        }
                    } catch {
                        results[idx] = -1;
                    } finally {
                        if (acquired) {
                            try { sem.Release(); } catch {}
                        }
                        try { cde.Signal(); } catch {}
                    }
                });
            }
            cde.Wait();
        } finally {
            try { cde.Dispose(); } catch {}
            try { sem.Dispose(); } catch {}
        }
        return results;
    }

    private static bool WaitLoopbackPortOpen(int port, int maxWaitMs, Stopwatch globalSw, ref long compareDeadlineMs, ref int stopRequested) {
        Stopwatch waitSw = Stopwatch.StartNew();
        while (Thread.VolatileRead(ref stopRequested) == 0) {
            long remGlobal = Interlocked.Read(ref compareDeadlineMs) - globalSw.ElapsedMilliseconds;
            if (remGlobal <= 0 || waitSw.ElapsedMilliseconds >= maxWaitMs) return false;
            TcpClient tcp = null;
            IAsyncResult iar = null;
            try {
                tcp = new TcpClient(AddressFamily.InterNetwork);
                iar = tcp.BeginConnect(IPAddress.Loopback, port, null, null);
                int slice = (int)Math.Min(80, Math.Min(remGlobal, maxWaitMs - waitSw.ElapsedMilliseconds));
                if (slice > 0 && iar.AsyncWaitHandle.WaitOne(slice)) {
                    tcp.EndConnect(iar);
                    return true;
                }
            } catch {
            } finally {
                if (iar != null) {
                    try { iar.AsyncWaitHandle.Close(); } catch {}
                }
                if (tcp != null) {
                    try { tcp.Close(); } catch {}
                }
            }
            if (Thread.VolatileRead(ref stopRequested) != 0) return false;
            Thread.Sleep(30);
        }
        return false;
    }

    private static bool MeasureHttpPayload36k(string url, WebProxy proxy, string connGroup, int reqTimeoutMs, int minBytes, int idx, HttpWebRequest[] activeReqs, ref int stopRequested, out int payloadMs) {
        payloadMs = -1;
        HttpWebRequest req = null;
        HttpWebResponse resp = null;
        Stream stream = null;
        try {
            req = (HttpWebRequest)WebRequest.Create(url);
            req.Method = "GET";
            req.Proxy = proxy;
            req.KeepAlive = false;
            req.AllowAutoRedirect = false;
            req.ConnectionGroupName = connGroup;
            req.Timeout = reqTimeoutMs;
            req.ReadWriteTimeout = reqTimeoutMs;
            Interlocked.Exchange(ref activeReqs[idx], req);
            if (Thread.VolatileRead(ref stopRequested) != 0) return false;

            Stopwatch sw = Stopwatch.StartNew();
            resp = (HttpWebResponse)req.GetResponse();
            stream = resp.GetResponseStream();
            if (stream == null) return false;
            byte[] buf = new byte[16384];
            int total = 0;
            while (Thread.VolatileRead(ref stopRequested) == 0) {
                int n = stream.Read(buf, 0, buf.Length);
                if (n <= 0) break;
                total += n;
                if (total >= minBytes) {
                    sw.Stop();
                    payloadMs = Math.Max(1, (int)sw.ElapsedMilliseconds);
                    return true;
                }
            }
            return false;
        } catch (WebException ex) {
            if (ex.Response != null) {
                try { ex.Response.Close(); } catch {}
            }
            return false;
        } catch {
            return false;
        } finally {
            Interlocked.Exchange(ref activeReqs[idx], null);
            if (stream != null) {
                try { stream.Close(); } catch {}
            }
            if (resp != null) {
                try { resp.Close(); } catch {}
            }
        }
    }

    private static bool MeasureHttp204(string url, WebProxy proxy, string connGroup, int reqTimeoutMs, int idx, HttpWebRequest[] activeReqs, ref int stopRequested, out int rttMs) {
        rttMs = -1;
        HttpWebRequest req = null;
        HttpWebResponse resp = null;
        try {
            req = (HttpWebRequest)WebRequest.Create(url);
            req.Method = "GET";
            req.Proxy = proxy;
            req.KeepAlive = false;
            req.AllowAutoRedirect = false;
            req.ConnectionGroupName = connGroup;
            req.Timeout = reqTimeoutMs;
            req.ReadWriteTimeout = reqTimeoutMs;
            Interlocked.Exchange(ref activeReqs[idx], req);
            if (Thread.VolatileRead(ref stopRequested) != 0) return false;

            Stopwatch sw = Stopwatch.StartNew();
            resp = (HttpWebResponse)req.GetResponse();
            sw.Stop();
            int code = (int)resp.StatusCode;
            if (code >= 200 && code < 400) {
                rttMs = Math.Max(1, (int)sw.ElapsedMilliseconds);
                return true;
            }
            return false;
        } catch (WebException ex) {
            if (ex.Response != null) {
                try { ex.Response.Close(); } catch {}
            }
            return false;
        } catch {
            return false;
        } finally {
            Interlocked.Exchange(ref activeReqs[idx], null);
            if (resp != null) {
                try { resp.Close(); } catch {}
            }
        }
    }

    public static int[] RaceHttpProxies(int[] proxyPorts, string primary36kUrl, string fallback36kUrl, string rtt204Url, string rtt204FallbackUrl, int minBytes, int timeoutMs, int compareWindowMs) {
        if (proxyPorts == null || proxyPorts.Length == 0) return new int[0];
        if (timeoutMs < 500) timeoutMs = 500;
        if (compareWindowMs < 100) compareWindowMs = 100;

        try {
            ServicePointManager.DefaultConnectionLimit = Math.Max(ServicePointManager.DefaultConnectionLimit, 64);
            ServicePointManager.Expect100Continue = false;
            ServicePointManager.SecurityProtocol |= (SecurityProtocolType)3072;
        } catch {}

        int count = proxyPorts.Length;
        int[] results = new int[count * 2];
        for (int i = 0; i < results.Length; i++) results[i] = -1;

        HttpWebRequest[] activeReqs = new HttpWebRequest[count];
        object resultsLock = new object();
        Stopwatch globalSw = Stopwatch.StartNew();
        long compareDeadlineMs = (long)timeoutMs;
        int firstCompleted = 0;
        int stopRequested = 0;
        CountdownEvent cde = new CountdownEvent(count);

        for (int i = 0; i < count; i++) {
            int idx = i;
            int port = proxyPorts[idx];
            Thread t = new Thread(delegate() {
                try {
                    if (port <= 0 || port > 65535) return;
                    long rem1 = Interlocked.Read(ref compareDeadlineMs) - globalSw.ElapsedMilliseconds;
                    if (rem1 <= 0) return;
                    int waitCap = (int)Math.Min(2200L, rem1);
                    if (!WaitLoopbackPortOpen(port, waitCap, globalSw, ref compareDeadlineMs, ref stopRequested)) return;

                    WebProxy proxy = new WebProxy("http://127.0.0.1:" + port);
                    string connGroup = "um_race_" + idx;

                    int payloadMs = -1;
                    long rem2 = Interlocked.Read(ref compareDeadlineMs) - globalSw.ElapsedMilliseconds;
                    if (rem2 <= 200 || Thread.VolatileRead(ref stopRequested) != 0) return;

                    bool got36k = false;
                    if (!string.IsNullOrEmpty(primary36kUrl)) {
                        got36k = MeasureHttpPayload36k(primary36kUrl, proxy, connGroup, (int)Math.Max(500L, rem2), minBytes, idx, activeReqs, ref stopRequested, out payloadMs);
                    }
                    if (!got36k && Thread.VolatileRead(ref stopRequested) == 0 && !string.IsNullOrEmpty(fallback36kUrl)) {
                        long rem2b = Interlocked.Read(ref compareDeadlineMs) - globalSw.ElapsedMilliseconds;
                        if (rem2b >= 1200) {
                            got36k = MeasureHttpPayload36k(fallback36kUrl, proxy, connGroup, (int)rem2b, minBytes, idx, activeReqs, ref stopRequested, out payloadMs);
                        }
                    }
                    if (!got36k || payloadMs <= 0) return;

                    int cleanRttMs = -1;
                    bool got204 = false;
                    long rem3 = Interlocked.Read(ref compareDeadlineMs) - globalSw.ElapsedMilliseconds;
                    if (Thread.VolatileRead(ref stopRequested) == 0 && rem3 >= 300 && !string.IsNullOrEmpty(rtt204Url)) {
                        got204 = MeasureHttp204(rtt204Url, proxy, connGroup, (int)rem3, idx, activeReqs, ref stopRequested, out cleanRttMs);
                    }
                    if (!got204 && Thread.VolatileRead(ref stopRequested) == 0 && !string.IsNullOrEmpty(rtt204FallbackUrl)) {
                        long rem3b = Interlocked.Read(ref compareDeadlineMs) - globalSw.ElapsedMilliseconds;
                        if (rem3b >= 800) {
                            got204 = MeasureHttp204(rtt204FallbackUrl, proxy, connGroup, (int)rem3b, idx, activeReqs, ref stopRequested, out cleanRttMs);
                        }
                    }
                    if (!got204 || cleanRttMs <= 0) {
                        if (Thread.VolatileRead(ref stopRequested) != 0) return;
                        cleanRttMs = Math.Max(1, payloadMs / 2);
                    }

                    lock (resultsLock) {
                        if (Thread.VolatileRead(ref stopRequested) != 0) return;
                        results[idx * 2] = cleanRttMs;
                        results[idx * 2 + 1] = payloadMs;
                    }

                    long el = globalSw.ElapsedMilliseconds;
                    long narrowed = Math.Min((long)timeoutMs, el + (long)compareWindowMs);
                    if (Interlocked.CompareExchange(ref firstCompleted, 1, 0) == 0) {
                        Interlocked.Exchange(ref compareDeadlineMs, narrowed);
                    }
                } catch {
                } finally {
                    try { cde.Signal(); } catch {}
                }
            });
            t.IsBackground = true;
            t.Start();
        }

        int[] snapshot = null;
        try {
            while (!cde.IsSet) {
                if (globalSw.ElapsedMilliseconds >= Interlocked.Read(ref compareDeadlineMs)) {
                    break;
                }
                Thread.Sleep(25);
            }
            lock (resultsLock) {
                Interlocked.Exchange(ref stopRequested, 1);
                snapshot = (int[])results.Clone();
            }
            for (int i = 0; i < count; i++) {
                HttpWebRequest r = Interlocked.Exchange(ref activeReqs[i], null);
                if (r != null) {
                    try { r.Abort(); } catch {}
                }
            }
            try { cde.Wait(400); } catch {}
        } finally {
            try { cde.Dispose(); } catch {}
        }
        return (snapshot != null) ? snapshot : results;
    }

    public static string[] ResolveIpv4UdpBatch(string[] hostnames, string dnsServer, int timeoutMs) {
        if (hostnames == null || hostnames.Length == 0 || string.IsNullOrEmpty(dnsServer)) {
            return new string[0];
        }
        if (timeoutMs < 200) timeoutMs = 200;
        List<string> hosts = new List<string>();
        for (int i = 0; i < hostnames.Length; i++) {
            if (!string.IsNullOrEmpty(hostnames[i])) {
                string h = hostnames[i].Trim();
                if (h.Length > 0) hosts.Add(h);
            }
        }
        if (hosts.Count == 0) return new string[0];

        object uniqLock = new object();
        HashSet<string> uniqIps = new HashSet<string>(StringComparer.Ordinal);
        CountdownEvent cde = new CountdownEvent(hosts.Count);
        try {
            for (int idx = 0; idx < hosts.Count; idx++) {
                string targetHost = hosts[idx];
                int seed = idx;
                Thread t = new Thread(delegate() {
                    UdpClient udp = null;
                    try {
                        byte txHi = (byte)(1 + ((Environment.TickCount + seed * 31) & 0x7E));
                        byte txLo = (byte)(1 + ((seed * 73 + 17) & 0xFE));
                        List<byte> pkt = new List<byte>(64);
                        pkt.Add(txHi); pkt.Add(txLo);
                        pkt.Add(0x01); pkt.Add(0x00);
                        pkt.Add(0x00); pkt.Add(0x01);
                        pkt.Add(0x00); pkt.Add(0x00);
                        pkt.Add(0x00); pkt.Add(0x00);
                        pkt.Add(0x00); pkt.Add(0x00);
                        string[] labels = targetHost.Split('.');
                        for (int li = 0; li < labels.Length; li++) {
                            if (string.IsNullOrEmpty(labels[li])) continue;
                            byte[] lb = Encoding.ASCII.GetBytes(labels[li]);
                            if (lb.Length > 63) continue;
                            pkt.Add((byte)lb.Length);
                            pkt.AddRange(lb);
                        }
                        pkt.Add(0x00);
                        pkt.Add(0x00); pkt.Add(0x01);
                        pkt.Add(0x00); pkt.Add(0x01);

                        udp = new UdpClient();
                        udp.Client.ReceiveTimeout = timeoutMs;
                        udp.Client.SendTimeout = timeoutMs;
                        byte[] pktBytes = pkt.ToArray();
                        udp.Send(pktBytes, pktBytes.Length, dnsServer, 53);
                        IPEndPoint ep = new IPEndPoint(IPAddress.Any, 0);
                        byte[] resp = udp.Receive(ref ep);
                        if (resp == null || resp.Length < 12) return;
                        if (resp[0] != txHi || resp[1] != txLo) return;
                        if ((resp[3] & 0x0F) != 0) return;
                        int ancount = (resp[6] << 8) | resp[7];
                        int pos = 12;
                        int guard = 0;
                        bool hitQPtr = false;
                        while (pos < resp.Length && resp[pos] != 0 && guard < 128) {
                            guard++;
                            if ((resp[pos] & 0xC0) == 0xC0) {
                                pos += 2;
                                hitQPtr = true;
                                break;
                            }
                            pos += (int)resp[pos] + 1;
                        }
                        if (!hitQPtr && pos < resp.Length && resp[pos] == 0) {
                            pos++;
                        }
                        pos += 4;
                        for (int a = 0; a < ancount && pos + 12 <= resp.Length; a++) {
                            int agu = 0;
                            while (pos < resp.Length && agu < 128) {
                                agu++;
                                if ((resp[pos] & 0xC0) == 0xC0) {
                                    pos += 2;
                                    break;
                                } else if (resp[pos] == 0) {
                                    pos++;
                                    break;
                                } else {
                                    pos += (int)resp[pos] + 1;
                                }
                            }
                            if (pos + 10 > resp.Length) break;
                            int rtype = (resp[pos] << 8) | resp[pos + 1];
                            int rdlen = (resp[pos + 8] << 8) | resp[pos + 9];
                            pos += 10;
                            if (rdlen < 0 || pos + rdlen > resp.Length) break;
                            if (rtype == 1 && rdlen == 4) {
                                string ipStr = resp[pos] + "." + resp[pos + 1] + "." + resp[pos + 2] + "." + resp[pos + 3];
                                lock (uniqLock) {
                                    uniqIps.Add(ipStr);
                                }
                            }
                            pos += rdlen;
                        }
                    } catch {
                    } finally {
                        if (udp != null) { try { udp.Close(); } catch {} }
                        try { cde.Signal(); } catch {}
                    }
                });
                t.IsBackground = true;
                t.Start();
            }
            cde.Wait(timeoutMs + 100);
        } catch {
        } finally {
            try { cde.Dispose(); } catch {}
        }
        lock (uniqLock) {
            string[] arr = new string[uniqIps.Count];
            uniqIps.CopyTo(arr);
            return arr;
        }
    }
}
'@
    try {
        Add-Type -TypeDefinition $proberCs -Language CSharp -ErrorAction Stop
    } catch {
        Write-DaemonLog "WARNING: UnityMeshFastProber compile failed: $_"
    }
}

if (-not ("UnityMeshControlHttpServer" -as [type])) {
    $ctrlHttpCs = @'
using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Net;
using System.Net.Sockets;
using System.Text;
using System.Threading;

public sealed class PendingControlRequest {
    public TcpClient Client;
    public string Method;
    public string Path;
    public string Body;
}

public static class UnityMeshControlHttpServer {
    private static readonly object _syncRoot = new object();
    private static readonly UTF8Encoding _utf8NoBom = new UTF8Encoding(false);
    private static TcpListener _listener = null;
    private static Thread _acceptThread = null;
    private static volatile bool _running = false;
    private static volatile string _authToken = "";
    private static volatile string _statusJson = "";
    private static volatile string[] _pacBypassDomains = new string[0];
    private static ConcurrentQueue<PendingControlRequest> _queue = new ConcurrentQueue<PendingControlRequest>();

    public static int PendingCount {
        get { return _queue.Count; }
    }

    public static void UpdateAuthToken(string token) {
        _authToken = (token != null) ? token.Trim() : "";
    }

    public static void UpdateStatusSnapshot(string json) {
        _statusJson = (json != null) ? json : "";
    }

    public static void UpdatePacBypassDomains(string[] domains) {
        if (domains == null || domains.Length == 0) {
            _pacBypassDomains = new string[0];
            return;
        }
        List<string> clean = new List<string>();
        HashSet<string> seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        for (int i = 0; i < domains.Length; i++) {
            string d = domains[i];
            if (string.IsNullOrEmpty(d)) continue;
            d = d.Trim().Trim('.').ToLowerInvariant();
            if (d.Length == 0 || d.Length > 253) continue;
            bool ok = true;
            for (int j = 0; j < d.Length; j++) {
                char c = d[j];
                if (!((c >= 'a' && c <= 'z') || (c >= '0' && c <= '9') || c == '.' || c == '-')) { ok = false; break; }
            }
            if (ok && seen.Add(d)) clean.Add(d);
        }
        _pacBypassDomains = clean.ToArray();
    }

    public static string BuildPacScript(int proxyPort) {
        string[] doms = _pacBypassDomains;
        StringBuilder sb = new StringBuilder();
        sb.Append("function FindProxyForURL(url, host) {\n");
        sb.Append("  var h = (host || \"\").toLowerCase().replace(/\\.$/, \"\");\n");
        sb.Append("  if (!h) return \"DIRECT\";\n");
        sb.Append("  var isV6 = (h.indexOf(\":\") !== -1);\n");
        sb.Append("  var hb = (h.charAt(0) === \"[\" && h.charAt(h.length - 1) === \"]\") ? h.slice(1, -1) : h;\n");
        sb.Append("  if (isV6) {\n");
        sb.Append("    if (hb === \"::1\" || /^f[cd][0-9a-f]{0,2}:/.test(hb) || /^fe[89ab][0-9a-f]:/.test(hb) || /^::ffff:(127\\.|10\\.|192\\.168\\.|169\\.254\\.|172\\.(1[6-9]|2\\d|3[01])\\.)/.test(hb)) return \"DIRECT\";\n");
        sb.Append("    return \"SOCKS5 127.0.0.1:").Append(proxyPort).Append("\";\n");
        sb.Append("  }\n");
        sb.Append("  if (h.indexOf(\".\") === -1 || h === \"localhost\" || ");
        sb.Append("/^127\\./.test(h) || /^10\\./.test(h) || /^192\\.168\\./.test(h) || /^169\\.254\\./.test(h) || ");
        sb.Append("/^172\\.(1[6-9]|2\\d|3[01])\\./.test(h)) return \"DIRECT\";\n");
        sb.Append("  var d = [");
        if (doms != null) {
            for (int i = 0; i < doms.Length; i++) {
                if (i > 0) sb.Append(',');
                sb.Append('"').Append(doms[i]).Append('"');
            }
        }
        sb.Append("];\n");
        sb.Append("  for (var i = 0; i < d.length; i++) {\n");
        sb.Append("    var x = d[i];\n");
        sb.Append("    if (h === x || (h.length > x.length && h.slice(-(x.length + 1)) === \".\" + x)) return \"DIRECT\";\n");
        sb.Append("  }\n");
        sb.Append("  return \"SOCKS5 127.0.0.1:").Append(proxyPort).Append("\";\n");
        sb.Append("}\n");
        return sb.ToString();
    }

    private static void SendPacResponse(TcpClient client, string pacBody) {
        if (client == null) return;
        try {
            NetworkStream stream = client.GetStream();
            byte[] bodyBytes = _utf8NoBom.GetBytes((pacBody != null) ? pacBody : "");
            string headerStr = "HTTP/1.1 200 OK\r\n" +
                               "Content-Type: application/x-ns-proxy-autoconfig; charset=utf-8\r\n" +
                               "Cache-Control: no-store\r\n" +
                               "Content-Length: " + bodyBytes.Length + "\r\n" +
                               "Connection: close\r\n\r\n";
            byte[] headerBytes = Encoding.ASCII.GetBytes(headerStr);
            stream.Write(headerBytes, 0, headerBytes.Length);
            if (bodyBytes.Length > 0) {
                stream.Write(bodyBytes, 0, bodyBytes.Length);
            }
            stream.Flush();
        } catch {}
    }

    public static bool TryDequeue(out PendingControlRequest req) {
        return _queue.TryDequeue(out req);
    }

    public static void Start(int port, string authToken) {
        lock (_syncRoot) {
            StopInternal();
            _authToken = (authToken != null) ? authToken.Trim() : "";
            _queue = new ConcurrentQueue<PendingControlRequest>();
            TcpListener listener = new TcpListener(IPAddress.Loopback, port);
            listener.Start();
            _listener = listener;
            _running = true;
            Thread t = new Thread(delegate() { AcceptLoop(listener); });
            t.IsBackground = true;
            _acceptThread = t;
            t.Start();
        }
    }

    public static void Stop() {
        lock (_syncRoot) {
            StopInternal();
        }
    }

    private static void StopInternal() {
        _running = false;
        TcpListener l = _listener;
        _listener = null;
        if (l != null) {
            try { l.Stop(); } catch {}
        }
        Thread at = _acceptThread;
        _acceptThread = null;
        if (at != null && at.IsAlive) {
            try { at.Join(300); } catch {}
        }
        PendingControlRequest dropped;
        while (_queue.TryDequeue(out dropped)) {
            if (dropped != null && dropped.Client != null) {
                CloseQuiet(dropped.Client);
            }
        }
    }

    private static void AcceptLoop(TcpListener listener) {
        while (_running && object.ReferenceEquals(_listener, listener)) {
            try {
                TcpClient client = listener.AcceptTcpClient();
                if (!_running) {
                    CloseQuiet(client);
                    break;
                }
                ThreadPool.QueueUserWorkItem(delegate(object state) {
                    HandleClient((TcpClient)state);
                }, client);
            } catch (SocketException) {
                if (!_running) break;
                Thread.Sleep(10);
            } catch (ObjectDisposedException) {
                break;
            } catch {
                if (!_running) break;
                Thread.Sleep(20);
            }
        }
    }

    private static void CloseQuiet(TcpClient client) {
        if (client == null) return;
        try { client.Close(); } catch {}
    }

    public static void SendJsonResponse(TcpClient client, int statusCode, string statusText, string jsonBody) {
        if (client == null) return;
        try {
            NetworkStream stream = client.GetStream();
            byte[] bodyBytes = _utf8NoBom.GetBytes((jsonBody != null) ? jsonBody : "");
            string headerStr = "HTTP/1.1 " + statusCode + " " + statusText + "\r\n" +
                               "Content-Type: application/json; charset=utf-8\r\n" +
                               "Content-Length: " + bodyBytes.Length + "\r\n" +
                               "Connection: close\r\n\r\n";
            byte[] headerBytes = Encoding.ASCII.GetBytes(headerStr);
            stream.Write(headerBytes, 0, headerBytes.Length);
            if (bodyBytes.Length > 0) {
                stream.Write(bodyBytes, 0, bodyBytes.Length);
            }
            stream.Flush();
        } catch {}
    }

    private static void HandleClient(TcpClient client) {
        bool keepOpenForQueue = false;
        try {
            client.ReceiveTimeout = 2000;
            client.SendTimeout = 65000;
            NetworkStream stream = client.GetStream();

            MemoryStream ms = new MemoryStream();
            byte[] buf = new byte[4096];
            int headerEnd = -1;
            Stopwatch ioSw = Stopwatch.StartNew();
            while (ms.Length < 16384 && ioSw.ElapsedMilliseconds < 4000) {
                int prevLen = (int)ms.Length;
                int n = stream.Read(buf, 0, buf.Length);
                if (n <= 0) break;
                ms.Write(buf, 0, n);
                byte[] arr = ms.GetBuffer();
                int total = (int)ms.Length;
                int scanStart = Math.Max(0, prevLen - 3);
                for (int i = scanStart; i <= total - 4; i++) {
                    if (arr[i] == 13 && arr[i + 1] == 10 && arr[i + 2] == 13 && arr[i + 3] == 10) {
                        headerEnd = i;
                        break;
                    }
                }
                if (headerEnd >= 0) break;
            }

            if (ms.Length >= 16384 && headerEnd < 0) {
                SendJsonResponse(client, 413, "Payload Too Large", "{\"error\":\"headers_too_large\"}");
                return;
            }
            if (headerEnd < 0) {
                if (ms.Length > 0) {
                    SendJsonResponse(client, 400, "Bad Request", "{\"error\":\"malformed_http\"}");
                }
                return;
            }

            byte[] allBytes = ms.ToArray();
            string headerText = Encoding.ASCII.GetString(allBytes, 0, headerEnd);
            string[] lines = headerText.Split(new string[] { "\r\n" }, StringSplitOptions.None);
            if (lines.Length == 0 || string.IsNullOrEmpty(lines[0])) {
                SendJsonResponse(client, 400, "Bad Request", "{\"error\":\"empty_request\"}");
                return;
            }

            string[] parts = lines[0].Split(' ');
            if (parts.Length < 2) {
                SendJsonResponse(client, 400, "Bad Request", "{\"error\":\"malformed_request_line\"}");
                return;
            }
            string method = parts[0].ToUpperInvariant();
            string rawPath = parts[1];
            int qIdx = rawPath.IndexOf('?');
            string path = (qIdx >= 0) ? rawPath.Substring(0, qIdx) : rawPath;

            Dictionary<string, string> headers = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
            for (int i = 1; i < lines.Length; i++) {
                string line = lines[i];
                int colon = line.IndexOf(':');
                if (colon > 0) {
                    string k = line.Substring(0, colon).Trim();
                    string v = line.Substring(colon + 1).Trim();
                    headers[k] = v;
                }
            }

            string te;
            if (headers.TryGetValue("transfer-encoding", out te) && te != null && te.ToLowerInvariant().Contains("chunked")) {
                SendJsonResponse(client, 501, "Not Implemented", "{\"error\":\"chunked_unsupported\"}");
                return;
            }

            int contentLen = 0;
            string clStr;
            if (headers.TryGetValue("content-length", out clStr)) {
                if (!int.TryParse(clStr, out contentLen)) {
                    SendJsonResponse(client, 400, "Bad Request", "{\"error\":\"invalid_content_length\"}");
                    return;
                }
            }
            if (contentLen < 0) {
                SendJsonResponse(client, 400, "Bad Request", "{\"error\":\"invalid_content_length\"}");
                return;
            }
            if (contentLen > 65536) {
                SendJsonResponse(client, 413, "Payload Too Large", "{\"error\":\"body_too_large\"}");
                return;
            }

            if (method == "GET" && path.StartsWith("/pac/", StringComparison.Ordinal) && path.EndsWith(".pac", StringComparison.Ordinal)) {
                string portPart = path.Substring(5, path.Length - 9);
                int pacPort = 0;
                if (portPart.Length == 5 && int.TryParse(portPart, out pacPort) && pacPort >= 10808 && pacPort <= 10899) {
                    SendPacResponse(client, BuildPacScript(pacPort));
                    return;
                }
            }

            string reqToken = "";
            string tokVal;
            if (headers.TryGetValue("x-unitymesh-token", out tokVal) && tokVal != null) {
                reqToken = tokVal;
            }
            string expectedToken = _authToken;
            if (string.IsNullOrEmpty(expectedToken) || !string.Equals(reqToken, expectedToken, StringComparison.Ordinal)) {
                SendJsonResponse(client, 403, "Forbidden", "{\"error\":\"forbidden\"}");
                return;
            }

            int bodyStart = headerEnd + 4;
            string bodyText = "";
            if (contentLen > 0) {
                MemoryStream bodyMs = new MemoryStream();
                int already = allBytes.Length - bodyStart;
                if (already > 0) {
                    int take = Math.Min(already, contentLen);
                    bodyMs.Write(allBytes, bodyStart, take);
                }
                while (bodyMs.Length < contentLen && ioSw.ElapsedMilliseconds < 4000) {
                    int rem = contentLen - (int)bodyMs.Length;
                    int n = stream.Read(buf, 0, Math.Min(buf.Length, rem));
                    if (n <= 0) break;
                    bodyMs.Write(buf, 0, n);
                }
                if (bodyMs.Length < contentLen) {
                    SendJsonResponse(client, 400, "Bad Request", "{\"error\":\"incomplete_body\"}");
                    return;
                }
                bodyText = Encoding.UTF8.GetString(bodyMs.ToArray());
            }

            string snap = _statusJson;
            if (method == "GET" && path == "/status" && !string.IsNullOrEmpty(snap)) {
                SendJsonResponse(client, 200, "OK", snap);
                return;
            }

            if (_queue.Count >= 64) {
                SendJsonResponse(client, 503, "Service Unavailable", "{\"error\":\"busy\"}");
                return;
            }

            PendingControlRequest pending = new PendingControlRequest();
            pending.Client = client;
            pending.Method = method;
            pending.Path = path;
            pending.Body = bodyText;
            _queue.Enqueue(pending);
            keepOpenForQueue = true;
        } catch {
            try { SendJsonResponse(client, 500, "Internal Server Error", "{\"error\":\"internal_error\"}"); } catch {}
        } finally {
            if (!keepOpenForQueue) {
                CloseQuiet(client);
            }
        }
    }
}
'@
    try {
        Add-Type -TypeDefinition $ctrlHttpCs -Language CSharp -ErrorAction Stop
    } catch {
        Write-DaemonLog "WARNING: UnityMeshControlHttpServer compile failed: $_"
    }
}

function Flush-SystemDnsCache {
    try {
        Clear-DnsClientCache -ErrorAction Stop
    } catch {
        try { ipconfig /flushdns | Out-Null } catch {}
    }
}

function Write-FileAtomicUtf8([string]$targetPath, [string]$content, [switch]$KeepBackup, [switch]$AdminOnlyAcl) {
    if ([string]::IsNullOrWhiteSpace($targetPath)) {
        throw "Write-FileAtomicUtf8: targetPath is empty"
    }
    $enc = New-Object System.Text.UTF8Encoding($false)
    $parentDir = [System.IO.Path]::GetDirectoryName($targetPath)
    if (-not [string]::IsNullOrWhiteSpace($parentDir) -and (-not (Test-Path -LiteralPath $parentDir))) {
        New-Item -ItemType Directory -Force -Path $parentDir | Out-Null
    }
    $tmpPath = "$targetPath.tmp." + [Guid]::NewGuid().ToString("N").Substring(0, 8)
    $bakPath = "$targetPath.bak"
    try {
        [System.IO.File]::WriteAllText($tmpPath, $content, $enc)
        if ($AdminOnlyAcl) {
            Set-AdminOnlyFileAcl $tmpPath
        }
        if (Test-Path -LiteralPath $targetPath) {
            try {
                if ($KeepBackup) {
                    [System.IO.File]::Replace($tmpPath, $targetPath, $bakPath, $true)
                    if ($AdminOnlyAcl -and (Test-Path -LiteralPath $bakPath)) {
                        Set-AdminOnlyFileAcl $bakPath
                    }
                } else {
                    [System.IO.File]::Replace($tmpPath, $targetPath, $null, $true)
                }
            } catch {
                if ($KeepBackup) {
                    try { [System.IO.File]::Copy($targetPath, $bakPath, $true) } catch {}
                    if ($AdminOnlyAcl -and (Test-Path -LiteralPath $bakPath)) {
                        Set-AdminOnlyFileAcl $bakPath
                    }
                }
                [System.IO.File]::Copy($tmpPath, $targetPath, $true)
                try { [System.IO.File]::Delete($tmpPath) } catch {}
            }
        } else {
            [System.IO.File]::Move($tmpPath, $targetPath)
        }
        if ($AdminOnlyAcl -and (Test-Path -LiteralPath $targetPath)) {
            Set-AdminOnlyFileAcl $targetPath
        }
    } finally {
        if (Test-Path -LiteralPath $tmpPath) {
            try { [System.IO.File]::Delete($tmpPath) } catch {}
        }
    }
}

function Read-TextWithBackupFallback([string]$primaryPath, [switch]$ValidateJson) {
    if ([string]::IsNullOrWhiteSpace($primaryPath)) { return $null }
    $candidates = @($primaryPath, "$primaryPath.bak")
    foreach ($cand in $candidates) {
        if (-not (Test-Path -LiteralPath $cand)) { continue }
        try {
            $raw = [System.IO.File]::ReadAllText($cand, [System.Text.Encoding]::UTF8)
            if ([string]::IsNullOrWhiteSpace($raw)) { continue }
            $trimmed = $raw.Trim([char]0xFEFF, [char]0)
            if ([string]::IsNullOrWhiteSpace($trimmed)) { continue }
            if ($ValidateJson) {
                $null = $trimmed | ConvertFrom-Json -ErrorAction Stop
            }
            if ($cand -ne $primaryPath) {
                Write-DaemonLog "WARNING: Recovered valid data from backup: $cand -> $primaryPath"
            }
            return $trimmed
        } catch {
            Write-DaemonLog "WARNING: Failed reading candidate $cand : $_"
        }
    }
    return $null
}
