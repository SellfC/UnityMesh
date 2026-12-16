$ErrorActionPreference = 'Continue'
$base = "C:\Users\Public\Documents\UnityMeshVPN"
$binDir = "$base\bin"
$logDir = "$base\logs"
New-Item -ItemType Directory -Force -Path $logDir | Out-Null

# Guard against duplicate daemon launches (e.g. direct elevated fallback + delayed Task Scheduler start)
try {
    $existingDaemon = Get-CimInstance Win32_Process -ErrorAction SilentlyContinue | Where-Object {
        $_.ProcessId -ne $PID -and $_.Name -eq "powershell.exe" -and $_.CommandLine -and ($_.CommandLine -match 'UnityMeshVPN\\run-vpn\.ps1')
    } | Select-Object -First 1
    if ($existingDaemon) {
        $apiAlive = $false
        $probeTcp = $null
        $iar = $null
        try {
            $probeTcp = New-Object System.Net.Sockets.TcpClient
            $iar = $probeTcp.BeginConnect("127.0.0.1", 10810, $null, $null)
            if ($iar.AsyncWaitHandle.WaitOne(150)) {
                $probeTcp.EndConnect($iar)
                $apiAlive = $true
            }
        } catch {}
        finally {
            if ($null -ne $iar -and $null -ne $iar.AsyncWaitHandle) { try { $iar.AsyncWaitHandle.Close() } catch {} }
            if ($null -ne $probeTcp) { try { $probeTcp.Close() } catch {} }
        }
        if ($apiAlive) { exit 0 }
    }
} catch {}

$daemonLog = "$logDir\daemon.log"
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)
$script:logWriteCount = 0

function Rotate-LogFile([string]$path, [int64]$maxBytes, [switch]$ForceRotate) {
    try {
        if (-not (Test-Path -LiteralPath $path)) { return }
        $len = (Get-Item -LiteralPath $path -ErrorAction Stop).Length
        if (-not $ForceRotate -and $len -le $maxBytes) { return }
        if ($len -le 0) { return }
        $prev = "$path.prev"
        if ($len -gt $maxBytes) {
            $tail = Get-Content -LiteralPath $path -Tail 1500 -Encoding UTF8 -ErrorAction SilentlyContinue
            if ($tail) {
                [System.IO.File]::WriteAllLines($prev, [string[]]@($tail), $utf8NoBom)
            }
            [System.IO.File]::WriteAllText($path, "", $utf8NoBom)
        } else {
            Move-Item -LiteralPath $path -Destination $prev -Force -ErrorAction SilentlyContinue
        }
    } catch {}
}

Rotate-LogFile $daemonLog 1048576 -ForceRotate
"" | Set-Content -Path $daemonLog -Encoding UTF8

function Write-DaemonLog([string]$msg) {
    try {
        $line = "[{0}] {1}" -f (Get-Date -Format "yyyy-MM-dd HH:mm:ss"), $msg
        Add-Content -Path $daemonLog -Value $line -Encoding UTF8 -ErrorAction SilentlyContinue
        $script:logWriteCount++
        if (($script:logWriteCount % 500) -eq 0) {
            Rotate-LogFile $daemonLog 1048576
        }
    } catch {}
}

$xrayExe        = "$binDir\xray.exe"
$sbExe          = "$binDir\sing-box.exe"
$xrayRuntimeCfg = "$base\xray.runtime.json"
$xrayRulesCfg   = "$base\xray.rules.json"
$xrayDirectCfg  = "$base\xray-direct.json"
$sbCfg          = "$base\sing-box.json"
$sbRuntimeCfg   = "$base\sing-box.runtime.json"
$hy2Cfg         = "$base\hy2-relay.json"
$probeDir       = "$base\probe"
$xrayAccessLog  = "$logDir\xray-access.log"
$statePath      = "$base\state.json"
$subsPath       = "$base\subscriptions.json"
$tokenPath      = "$base\auth.token"
$script:hy2Proc = $null

function Get-MonoSec {
    return ([double][System.Diagnostics.Stopwatch]::GetTimestamp()) / ([double][System.Diagnostics.Stopwatch]::Frequency)
}

function Set-AdminOnlyFileAcl([string]$filePath) {
    if ([string]::IsNullOrWhiteSpace($filePath) -or (-not (Test-Path -LiteralPath $filePath))) { return }
    try {
        $fs = New-Object System.Security.AccessControl.FileSecurity
        $fs.SetAccessRuleProtection($true, $false)
        $sysSid = New-Object System.Security.Principal.SecurityIdentifier("S-1-5-18")
        $admSid = New-Object System.Security.Principal.SecurityIdentifier("S-1-5-32-544")
        $rights = [System.Security.AccessControl.FileSystemRights]::FullControl
        $allow  = [System.Security.AccessControl.AccessControlType]::Allow
        $fs.AddAccessRule((New-Object System.Security.AccessControl.FileSystemAccessRule($sysSid, $rights, $allow)))
        $fs.AddAccessRule((New-Object System.Security.AccessControl.FileSystemAccessRule($admSid, $rights, $allow)))
        [System.IO.File]::SetAccessControl($filePath, $fs)
    } catch {}
}

function Ensure-AdminOnlyProbeDir {
    try {
        if (-not (Test-Path -LiteralPath $probeDir -PathType Container)) {
            New-Item -ItemType Directory -Force -Path $probeDir | Out-Null
        }
        $ds = New-Object System.Security.AccessControl.DirectorySecurity
        $ds.SetAccessRuleProtection($true, $false)
        $sysSid = New-Object System.Security.Principal.SecurityIdentifier("S-1-5-18")
        $admSid = New-Object System.Security.Principal.SecurityIdentifier("S-1-5-32-544")
        $rights = [System.Security.AccessControl.FileSystemRights]::FullControl
        $inh    = [System.Security.AccessControl.InheritanceFlags]([System.Security.AccessControl.InheritanceFlags]::ContainerInherit -bor [System.Security.AccessControl.InheritanceFlags]::ObjectInherit)
        $prop   = [System.Security.AccessControl.PropagationFlags]::None
        $allow  = [System.Security.AccessControl.AccessControlType]::Allow
        $ds.AddAccessRule((New-Object System.Security.AccessControl.FileSystemAccessRule($sysSid, $rights, $inh, $prop, $allow)))
        $ds.AddAccessRule((New-Object System.Security.AccessControl.FileSystemAccessRule($admSid, $rights, $inh, $prop, $allow)))
        [System.IO.Directory]::SetAccessControl($probeDir, $ds)
        return $probeDir
    } catch {
        return $logDir
    }
}

try { [System.Diagnostics.Process]::GetCurrentProcess().PriorityClass = [System.Diagnostics.ProcessPriorityClass]::Normal } catch {}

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
using System.Text;
using System.Threading;

public static class UnityMeshFastProber {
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
}
'@
    try {
        Add-Type -TypeDefinition $proberCs -Language CSharp -ErrorAction Stop
    } catch {
        Write-DaemonLog "WARNING: UnityMeshFastProber compile failed: $_"
    }
}

function Flush-SystemDnsCache {
    try {
        Clear-DnsClientCache -ErrorAction Stop
    } catch {
        try { ipconfig /flushdns | Out-Null } catch {}
    }
}

$authToken = ""
if (Test-Path -LiteralPath $tokenPath) {
    $rawTok = Get-Content -LiteralPath $tokenPath -Raw -Encoding UTF8 -ErrorAction SilentlyContinue
    if ($null -ne $rawTok) { $authToken = $rawTok.Trim() }
} else {
    Write-DaemonLog "WARNING: auth.token not found at $tokenPath"
}

$script:discordDomains = @(
    "discord.com", "discord.gg", "discordapp.com", "discordapp.net", "discord.media",
    "discord.co", "discord.app", "discord.design", "discord.dev", "discord.gift",
    "discord.gifts", "discord.new", "discord.store", "discord.tools", "discordcdn.com",
    "discordmerch.com", "discordpartygames.com", "discordactivities.com", "discord-activities.com",
    "discordsays.com", "discordsez.com", "discordstatus.com", "dis.gd",
    "discord-attachments-uploads-prd.storage.googleapis.com", "tenor.com"
)
$script:spotifyDomains = @("spotify.com", "scdn.co", "spotifycdn.com")
$script:robloxCdnDomains = @("rbxcdn.com")
$script:discordVoiceCidrs = @(
    "104.29.0.0/16", "162.159.128.0/17", "66.22.192.0/18", "138.128.136.0/21",
    "34.0.192.0/18", "34.1.192.0/18", "34.88.0.0/16", "34.90.0.0/15",
    "34.118.0.0/16", "34.141.128.0/17", "34.159.0.0/16", "35.204.0.0/16",
    "35.207.0.0/16", "35.213.128.0/18", "35.214.0.0/16", "35.215.0.0/16",
    "35.217.0.0/16", "35.219.0.0/16", "35.228.0.0/16"
)
$script:telegramDomains = @(
    "telegram.org", "t.me", "telegra.ph", "tdesktop.com", "telesco.pe", "telegram.me", "tg.dev"
)
$script:telegramCidrs = @(
    "91.108.56.0/22", "91.108.4.0/22", "91.108.8.0/22", "91.108.16.0/22", "91.108.12.0/22",
    "149.154.160.0/20", "91.105.192.0/23", "91.108.20.0/22", "185.76.151.0/24"
)
$script:telegramIpv6Cidrs = @(
    "2001:b28:f230::/44", "2001:67c:4e8::/48", "2a0a:f280::/32"
)

function New-DefaultApps([bool]$discordEnabled) {
    return @(
        [ordered]@{
            id        = "spotify"
            name      = "Spotify"
            exe       = "Spotify.exe"
            mode      = "spotify"
            port      = 10811
            http_port = 0
            enabled   = $true
            builtin   = $true
            domains   = ""
        },
        [ordered]@{
            id        = "discord"
            name      = "Discord"
            exe       = "Discord.exe"
            mode      = "discord_tun"
            port      = 0
            http_port = 0
            enabled   = $discordEnabled
            builtin   = $true
            domains   = ""
        },
        [ordered]@{
            id        = "serein"
            name      = "Serein"
            exe       = "serein.exe"
            mode      = "serein_tun"
            port      = 10817
            http_port = 10818
            enabled   = $true
            builtin   = $true
            domains   = ""
        },
        [ordered]@{
            id        = "telegram"
            name      = "Telegram"
            exe       = "Telegram.exe"
            mode      = "telegram_tun"
            port      = 10815
            http_port = 10816
            enabled   = $true
            builtin   = $true
            domains   = ""
        }
    )
}

$script:subscriptions = New-Object System.Collections.ArrayList

$script:state = [ordered]@{
    autostart_vpn         = $true
    discord_tun_enabled   = $true
    bypass_ru             = $true
    full_vpn              = $false
    active_profile        = ""
    preferred_profile     = "auto"
    profile_epoch         = 3
    apps                  = (New-DefaultApps $true)
    ignored_exes          = @()
    custom_direct_domains = @()
    custom_proxy_domains  = @()
    network_profiles      = [ordered]@{}
}

function Escape-JsonAscii([string]$s) {
    if ($null -eq $s) { return "" }
    $sb = New-Object System.Text.StringBuilder
    foreach ($ch in $s.ToCharArray()) {
        $code = [int]$ch
        if ($ch -eq '"') { [void]$sb.Append('\"') }
        elseif ($ch -eq '\') { [void]$sb.Append('\\') }
        elseif ($ch -eq "`r") { [void]$sb.Append('\r') }
        elseif ($ch -eq "`n") { [void]$sb.Append('\n') }
        elseif ($ch -eq "`t") { [void]$sb.Append('\t') }
        elseif ($code -lt 32 -or $code -gt 126) { [void]$sb.AppendFormat("\u{0:x4}", $code) }
        else { [void]$sb.Append($ch) }
    }
    return $sb.ToString()
}

function Format-JsonStringArray([string[]]$items) {
    $parts = @()
    foreach ($it in $items) {
        $parts += ('"' + (Escape-JsonAscii $it) + '"')
    }
    return "[" + ($parts -join ",") + "]"
}

function Format-JsonStringMap($map) {
    if ($null -eq $map) { return "{}" }
    $parts = @()
    foreach ($k in $map.Keys) {
        $v = [string]$map[$k]
        $parts += ('"' + (Escape-JsonAscii ([string]$k)) + '":"' + (Escape-JsonAscii $v) + '"')
    }
    return "{" + ($parts -join ",") + "}"
}

function Format-AppsJson($appsList) {
    $b = { param([bool]$v) if ($v) { "true" } else { "false" } }
    $parts = @()
    foreach ($a in $appsList) {
        $parts += ('{{"id":"{0}","name":"{1}","exe":"{2}","mode":"{3}","port":{4},"http_port":{5},"enabled":{6},"builtin":{7},"domains":"{8}","extra_cidrs":"{9}"}}' -f `
            (Escape-JsonAscii ([string]$a.id)),
            (Escape-JsonAscii ([string]$a.name)),
            (Escape-JsonAscii ([string]$a.exe)),
            (Escape-JsonAscii ([string]$a.mode)),
            ([int]$a.port),
            ([int]$a.http_port),
            (& $b ([bool]$a.enabled)),
            (& $b ([bool]$a.builtin)),
            (Escape-JsonAscii ([string]$a.domains)),
            (Escape-JsonAscii ([string]$a.extra_cidrs)))
    }
    return "[" + ($parts -join ",") + "]"
}

function Get-AppById([string]$id) {
    foreach ($a in $script:state.apps) {
        if ($a.id -eq $id) { return $a }
    }
    return $null
}

function Get-AllSubscriptionNodes {
    $all = New-Object System.Collections.ArrayList
    foreach ($sub in $script:subscriptions) {
        if ($null -eq $sub -or $null -eq $sub.nodes) { continue }
        foreach ($n in $sub.nodes) {
            if ($null -ne $n) { [void]$all.Add($n) }
        }
    }
    return @($all.ToArray())
}

function Get-ProfileById([string]$id) {
    if ([string]::IsNullOrWhiteSpace($id)) { return $null }
    foreach ($sub in $script:subscriptions) {
        if ($null -eq $sub -or $null -eq $sub.nodes) { continue }
        foreach ($n in $sub.nodes) {
            if ($n.id -eq $id) { return $n }
        }
    }
    return $null
}

function Get-SubscriptionById([string]$subId) {
    if ([string]::IsNullOrWhiteSpace($subId)) { return $null }
    foreach ($sub in $script:subscriptions) {
        if ($sub.id -eq $subId) { return $sub }
    }
    return $null
}

function Get-ActiveProfile {
    $curId = [string]$script:state.active_profile
    $found = Get-ProfileById $curId
    if ($null -ne $found) { return $found }
    $pref = [string]$script:state.preferred_profile
    if ($pref -and $pref.StartsWith("sub_auto_")) {
        $subObj = Get-SubscriptionById $pref.Substring(9)
        if ($subObj -and $subObj.nodes -and $subObj.nodes.Count -gt 0) {
            return $subObj.nodes[0]
        }
    }
    $all = @(Get-AllSubscriptionNodes)
    if ($all.Count -gt 0) { return $all[0] }
    return $null
}

function Switch-NextProfile([string]$reason) {
    $cur = Get-ActiveProfile
    if ($null -eq $cur) { return $null }
    if ($cur.is_sub -and $cur.sub_id) {
        $sub = Get-SubscriptionById $cur.sub_id
        if ($sub -and $sub.nodes.Count -gt 1) {
            $idx = 0
            for ($i = 0; $i -lt $sub.nodes.Count; $i++) {
                if ($sub.nodes[$i].id -eq $cur.id) {
                    $idx = ($i + 1) % $sub.nodes.Count
                    break
                }
            }
            $next = $sub.nodes[$idx]
            $script:state.active_profile = $next.id
            Save-State
            Write-DaemonLog "Switching subscription node ($($cur.id) -> $($next.id)): $reason"
            return $next
        }
    }
    $all = @(Get-AllSubscriptionNodes)
    if ($all.Count -gt 1) {
        $idx = 0
        for ($i = 0; $i -lt $all.Count; $i++) {
            if ($all[$i].id -eq $cur.id) {
                $idx = ($i + 1) % $all.Count
                break
            }
        }
        $next = $all[$idx]
        $script:state.active_profile = $next.id
        Save-State
        Write-DaemonLog "Switching VPN node ($($cur.id) -> $($next.id)): $reason"
        return $next
    }
    return $null
}

function ConvertFrom-SafeBase64([string]$b64) {
    if ([string]::IsNullOrWhiteSpace($b64)) { return "" }
    $clean = ($b64.Trim().TrimStart([char]0xFEFF) -replace '\s+', '').Replace('-', '+').Replace('_', '/')
    while (($clean.Length % 4) -ne 0) { $clean += "=" }
    try {
        return [System.Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($clean))
    } catch {
        return ""
    }
}

function Parse-UriQueryMap([string]$qStr) {
    $map = @{}
    if ([string]::IsNullOrWhiteSpace($qStr)) { return $map }
    foreach ($pair in ($qStr -split '&')) {
        if ([string]::IsNullOrWhiteSpace($pair)) { continue }
        $kv = $pair -split '=', 2
        $kRaw = [string]$kv[0]
        try { $k = ([Uri]::UnescapeDataString($kRaw)).Trim().ToLowerInvariant() } catch { $k = $kRaw.Trim().ToLowerInvariant() }
        $v = ""
        if ($kv.Count -gt 1) {
            $vRaw = [string]$kv[1]
            try { $v = [Uri]::UnescapeDataString($vRaw) } catch { $v = $vRaw }
        }
        if ($k) { $map[$k] = $v }
    }
    return $map
}

function Test-IsRuNode([string]$name, [string]$hostStr) {
    $n = if ($name) { $name } else { "" }
    $h = if ($hostStr) { $hostStr.Trim().ToLowerInvariant() } else { "" }
    if ($h -match '\.(ru|su)$') { return $true }
    if ($n -match [char]0xD83C) {
        if ($n.Contains([char]::ConvertFromUtf32(0x1F1F7) + [char]::ConvertFromUtf32(0x1F1FA))) { return $true }
    }
    if ($n -match '(?i)(москва|moscow|питер|санкт-петербург|spb|россия|russia|\bрф\b|\bртк\b|beeline|билайн|мегафон|megafon|\bмтс\b|\bmts\b|теле2|yota|\bru\b)') {
        return $true
    }
    return $false
}

function Detect-NodeCountry([string]$name, [bool]$isRu) {
    if ($isRu) { return "RU" }
    $n = if ($name) { $name } else { "" }
    # Decode any UTF-16 Regional Indicator flag pair (U+1F1E6..U+1F1FF -> A..Z)
    for ($i = 0; $i -le ($n.Length - 4); $i++) {
        if ([int][char]$n[$i] -eq 0xD83C -and [int][char]$n[$i + 2] -eq 0xD83C) {
            $l1 = [int][char]$n[$i + 1]
            $l2 = [int][char]$n[$i + 3]
            if ($l1 -ge 0xDDE6 -and $l1 -le 0xDDFF -and $l2 -ge 0xDDE6 -and $l2 -le 0xDDFF) {
                $c1 = [char](65 + ($l1 - 0xDDE6))
                $c2 = [char](65 + ($l2 - 0xDDE6))
                return ($c1 + $c2)
            }
        }
    }
    if ($n -match '(?i)(нидерланд|netherland|amsterdam)') { return "NL" }
    if ($n -match '(?i)(герман|german|frankfurt)') { return "DE" }
    if ($n -match '(?i)(польш|poland|warsaw)') { return "PL" }
    if ($n -match '(?i)(финлянд|finland|helsinki)') { return "FI" }
    if ($n -match '(?i)(швец|sweden|stockholm)') { return "SE" }
    if ($n -match '(?i)(инди|india|bangalore|mumbai)') { return "IN" }
    if ($n -match '(?i)(франц|france|paris)') { return "FR" }
    if ($n -match '(?i)(великобр|london|britain|england)') { return "GB" }
    if ($n -match '(?i)(сша|usa|united states)') { return "US" }
    if ($n -match '(?i)(сингапур|singapore)') { return "SG" }
    if ($n -match '(?i)(турц|turkey|istanbul)') { return "TR" }
    if ($n -match '(?i)(казах|kazakh|almaty)') { return "KZ" }
    if ($n -match '(?i)(украин|ukraine)') { return "UA" }
    if ($n -match '(?i)(швейцар|switzerland|zurich)') { return "CH" }
    if ($n -match '(?i)(австр|austria|vienna)') { return "AT" }
    if ($n -match '(?i)(эстон|estonia|tallinn)') { return "EE" }
    if ($n -match '(?i)(латв|latvia|riga)') { return "LV" }
    if ($n -match '(?i)(литв|lithuania|vilnius)') { return "LT" }
    if ($n -match '(?i)(чех|czech|prague)') { return "CZ" }
    if ($n -match '(?i)(евро|euro)') { return "EU" }
    if ($n -match '(?-i)\b(NL|DE|PL|FI|SE|IN|FR|UK|GB|US|SG|TR|KZ|UA|CH|AT|EE|LV|LT|CZ|EU)\b') {
        $cc = $matches[1]
        if ($cc -eq "UK") { return "GB" }
        return $cc
    }
    return "WW"
}

function Get-NodeStableKey([string]$scheme, [string]$hostStr, [int]$port, [string]$cleanName) {
    $raw = "{0}|{1}|{2}|{3}" -f $scheme.ToLowerInvariant(), $hostStr.ToLowerInvariant(), $port, $cleanName
    $sha = [System.Security.Cryptography.SHA256]::Create()
    try {
        $bytes = $sha.ComputeHash([System.Text.Encoding]::UTF8.GetBytes($raw))
        return ([BitConverter]::ToString($bytes, 0, 6)).Replace("-", "").ToLowerInvariant()
    } finally {
        $sha.Dispose()
    }
}

function Test-IsBlockedNodeHost([string]$hostName) {
    if ([string]::IsNullOrWhiteSpace($hostName)) { return $true }
    $clean = $hostName.Trim().Trim('[', ']').TrimEnd('.').ToLowerInvariant()
    if ([string]::IsNullOrWhiteSpace($clean) -or $clean -eq "localhost") { return $true }
    [System.Net.IPAddress]$ip = $null
    if ([System.Net.IPAddress]::TryParse($clean, [ref]$ip)) {
        if ([System.Net.IPAddress]::IsLoopback($ip)) { return $true }
        if ($ip.Equals([System.Net.IPAddress]::Any) -or $ip.Equals([System.Net.IPAddress]::IPv6Any)) { return $true }
        if ($ip.IsIPv4MappedToIPv6) {
            $v4 = $ip.MapToIPv4()
            if ([System.Net.IPAddress]::IsLoopback($v4) -or $v4.Equals([System.Net.IPAddress]::Any)) { return $true }
        }
    }
    return $false
}

function Parse-SubscriptionUri([string]$uriLine, [string]$subId, [int]$idx) {
    if ([string]::IsNullOrWhiteSpace($uriLine)) { return $null }
    $line = $uriLine.Trim()
    if ($line -notmatch '^([a-zA-Z0-9+.-]+)://(.*)$') { return $null }
    $scheme = $matches[1].ToLowerInvariant()
    $body = $matches[2]
    if ($scheme -eq "hy2") { $scheme = "hysteria2" }
    if ($scheme -notin @("vless", "trojan", "hysteria2", "vmess", "ss")) { return $null }

    $remark = ""
    $hashIdx = $body.IndexOf('#')
    if ($hashIdx -ge 0) {
        $remarkRaw = $body.Substring($hashIdx + 1)
        $body = $body.Substring(0, $hashIdx)
        try { $remark = [Uri]::UnescapeDataString($remarkRaw).Trim() } catch { $remark = $remarkRaw.Trim() }
    }

    if ($remark -match ([char]::ConvertFromUtf32(0x2B07) + '|⬇️|↓')) { return $null }

    if ($scheme -eq "vmess" -and ($body -notmatch '@')) {
        $vmJsonRaw = ConvertFrom-SafeBase64 $body
        if ([string]::IsNullOrWhiteSpace($vmJsonRaw)) { return $null }
        try {
            $vm = $vmJsonRaw | ConvertFrom-Json
            $vmHost = ([string]$vm.add).Trim().Trim('[', ']')
            $vmPort = [int]$vm.port
            if ((Test-IsBlockedNodeHost $vmHost) -or $vmPort -le 0 -or $vmPort -gt 65535) { return $null }
            $nm = if (-not [string]::IsNullOrWhiteSpace([string]$vm.ps)) { [string]$vm.ps } elseif (-not [string]::IsNullOrWhiteSpace($remark)) { $remark } else { "$vmHost`:$vmPort" }
            $isRu = Test-IsRuNode $nm $vmHost
            $cCode = Detect-NodeCountry $nm $isRu
            $nKey = Get-NodeStableKey "vmess" $vmHost $vmPort $nm
            $vmNet = if ($vm.net) { ([string]$vm.net).ToLowerInvariant() } else { "tcp" }
            $vmTlsRaw = ""
            if ($vm.tls -is [bool]) {
                $vmTlsRaw = if ([bool]$vm.tls) { "tls" } else { "none" }
            } elseif ($null -ne $vm.tls) {
                $vmTlsRaw = ([string]$vm.tls).Trim().ToLowerInvariant()
                if ($vmTlsRaw -eq "true" -or $vmTlsRaw -eq "1") { $vmTlsRaw = "tls" }
                elseif ([string]::IsNullOrWhiteSpace($vmTlsRaw)) { $vmTlsRaw = "none" }
            } else {
                $vmTlsRaw = "none"
            }
            $vmInsec = ""
            if ($null -ne $vm.allowInsecure -and ([string]$vm.allowInsecure -in @("True", "true", "1"))) { $vmInsec = "1" }
            elseif ($null -ne $vm.'skip-cert-verify' -and ([string]$vm.'skip-cert-verify' -in @("True", "true", "1"))) { $vmInsec = "1" }
            $qMap = @{
                uuid          = [string]$vm.id
                aid           = $(if ($null -ne $vm.aid) { [int]$vm.aid } else { 0 })
                scy           = $(if ($vm.scy) { [string]$vm.scy } else { "auto" })
                type          = $vmNet
                security      = $vmTlsRaw
                path          = [string]$vm.path
                host          = [string]$vm.host
                sni           = $(if ($vm.sni) { [string]$vm.sni } else { [string]$vm.host })
                fp            = [string]$vm.fp
                alpn          = [string]$vm.alpn
                servicename   = $(if ($vmNet -eq "grpc") { [string]$vm.path } else { "" })
                mode          = $(if ($vmNet -eq "grpc") { [string]$vm.type } else { "" })
                allowinsecure = $vmInsec
            }
            return @{
                id       = ("sub_" + $subId + "_" + $nKey)
                key      = $nKey
                sub_id   = $subId
                name     = $nm
                label    = $nm
                scheme   = "vmess"
                network  = "sub_xray"
                host     = $vmHost
                port     = $vmPort
                country  = $cCode
                is_ru    = $isRu
                uri      = $line
                rtt_ms   = -1
                is_sub   = $true
                info     = $qMap
            }
        } catch {
            return $null
        }
    }

    if ($scheme -eq "ss") {
        $ssSplit = $body -split '\?', 2
        if ($ssSplit[0] -notmatch '@') {
            $ssMain = $ssSplit[0].TrimEnd('/')
            $decSs = ConvertFrom-SafeBase64 $ssMain
            if ($decSs) {
                $body = if ($ssSplit.Count -gt 1 -and $ssSplit[1]) { $decSs + "?" + $ssSplit[1] } else { $decSs }
            }
        }
    }

    $qSplit = $body -split '\?', 2
    $beforeQuery = $qSplit[0]
    $qStr = if ($qSplit.Count -gt 1 -and $null -ne $qSplit[1]) { $qSplit[1] } else { "" }
    if ($beforeQuery -notmatch '^(.+)@(\[[^\]]+\]|[^:/?#]+)(?::(\d+))?(?:/[^?#]*)?$') { return $null }
    $userRaw = $matches[1]
    $hostStr = $matches[2].Trim('[', ']')
    $portVal = 443
    if ($matches[3]) {
        if (-not [int]::TryParse($matches[3], [ref]$portVal)) { return $null }
    }

    if ((Test-IsBlockedNodeHost $hostStr) -or $portVal -le 0 -or $portVal -gt 65535) {
        return $null
    }

    $userDecoded = $userRaw
    try { $userDecoded = [Uri]::UnescapeDataString($userRaw) } catch {}
    $qMap = Parse-UriQueryMap $qStr

    if ($scheme -eq "ss" -and ($userDecoded -notmatch ':')) {
        $ssAuth = ConvertFrom-SafeBase64 $userDecoded
        if ($ssAuth -match ':') { $userDecoded = $ssAuth }
    }

    $nm = if (-not [string]::IsNullOrWhiteSpace($remark)) { $remark } else { "$hostStr`:$portVal" }
    $isRu = Test-IsRuNode $nm $hostStr
    $cCode = Detect-NodeCountry $nm $isRu
    $nKey = Get-NodeStableKey $scheme $hostStr $portVal $nm

    $infoObj = @{
        user  = $userDecoded
        host  = $hostStr
        port  = $portVal
        query = $qMap
    }
    $netKind = if ($scheme -eq "hysteria2") { "hy2_udp" } else { "sub_xray" }

    return @{
        id       = ("sub_" + $subId + "_" + $nKey)
        key      = $nKey
        sub_id   = $subId
        name     = $nm
        label    = $nm
        scheme   = $scheme
        network  = $netKind
        host     = $hostStr
        port     = $portVal
        country  = $cCode
        is_ru    = $isRu
        uri      = $line
        rtt_ms   = -1
        is_sub   = $true
        sni      = $(if ($qMap["sni"]) { $qMap["sni"] } else { $hostStr })
        info     = $infoObj
    }
}

function Rebuild-SubscriptionNodes($sub, $oldRttByKey) {
    $exclSet = @{}
    foreach ($ek in @($sub.excluded_keys)) {
        if (-not [string]::IsNullOrWhiteSpace([string]$ek)) {
            $exclSet[([string]$ek).Trim()] = $true
        }
    }
    $nodesList = New-Object System.Collections.ArrayList
    $seenKeys = @{}
    $idx = 0
    foreach ($u in @($sub.raw_uris)) {
        $parsed = $null
        try {
            $parsed = Parse-SubscriptionUri ([string]$u) ([string]$sub.id) $idx
        } catch {
            $parsed = $null
        }
        $idx++
        if ($null -eq $parsed) { continue }
        if ($seenKeys.ContainsKey($parsed.key)) { continue }
        $seenKeys[$parsed.key] = $true
        if ($exclSet.ContainsKey($parsed.key)) { continue }
        if ($null -ne $oldRttByKey -and $oldRttByKey.ContainsKey($parsed.key)) {
            $parsed.rtt_ms = [int]$oldRttByKey[$parsed.key]
        }
        [void]$nodesList.Add($parsed)
    }
    $sub.nodes = $nodesList
}

function Fetch-SubscriptionPayload([string]$url) {
    if ([string]::IsNullOrWhiteSpace($url)) { return $null }
    $cleanUrl = $url.Trim()
    if ($cleanUrl -notmatch '^https?://') { return $null }
    try { [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12 } catch {}

    $attempts = @("")
    if (Test-PortListening 10813) { $attempts = @("", "http://127.0.0.1:10813") }

    $rawBody = ""
    $profTitle = ""
    foreach ($px in $attempts) {
        $resp = $null
        $sr = $null
        try {
            $req = [System.Net.HttpWebRequest]::Create($cleanUrl)
            $req.Method = "GET"
            $req.UserAgent = "v2rayN/6.45"
            $req.Timeout = 15000
            $req.ReadWriteTimeout = 15000
            if ($px) {
                $req.Proxy = New-Object System.Net.WebProxy($px)
            } else {
                $req.Proxy = $null
            }
            $resp = $req.GetResponse()
            $hdrTitle = $resp.Headers["profile-title"]
            if (-not [string]::IsNullOrWhiteSpace($hdrTitle)) {
                $ht = $hdrTitle.Trim()
                if ($ht -match '^base64:(.+)$') {
                    $decTitle = ConvertFrom-SafeBase64 $matches[1]
                    if ($decTitle) { $profTitle = $decTitle.Trim() }
                } else {
                    $profTitle = $ht
                }
            }
            $sr = New-Object System.IO.StreamReader($resp.GetResponseStream(), [System.Text.Encoding]::UTF8)
            $rawBody = $sr.ReadToEnd()
            if (-not [string]::IsNullOrWhiteSpace($rawBody)) { break }
        } catch {
            try {
                $ex = $_.Exception
                if ($null -ne $ex -and $ex -is [System.Net.WebException] -and $null -ne $ex.Response) { $ex.Response.Close() }
                elseif ($null -ne $ex -and $null -ne $ex.InnerException -and $ex.InnerException -is [System.Net.WebException] -and $null -ne $ex.InnerException.Response) { $ex.InnerException.Response.Close() }
            } catch {}
            $rawBody = ""
        } finally {
            if ($null -ne $sr) { try { $sr.Dispose() } catch {} }
            if ($null -ne $resp) { try { $resp.Close() } catch {} }
        }
    }

    if ([string]::IsNullOrWhiteSpace($rawBody)) { return $null }
    $trimmed = $rawBody.Trim().TrimStart([char]0xFEFF)
    $textContent = $trimmed
    if ($trimmed -notmatch '^(vless|trojan|hysteria2|hy2|vmess|ss)://') {
        $decoded = ConvertFrom-SafeBase64 $trimmed
        if (-not [string]::IsNullOrWhiteSpace($decoded)) {
            $textContent = $decoded.TrimStart([char]0xFEFF)
        }
    }

    $uris = New-Object System.Collections.ArrayList
    foreach ($ln in ($textContent -split "`r?`n")) {
        $t = $ln.Trim().TrimStart([char]0xFEFF)
        if ($t -match '^(vless|trojan|hysteria2|hy2|vmess|ss)://') {
            [void]$uris.Add($t)
        }
    }
    return @{
        title = $profTitle
        uris  = $uris.ToArray()
    }
}

function Load-Subscriptions {
    $script:subscriptions = New-Object System.Collections.ArrayList
    if (-not (Test-Path -LiteralPath $subsPath)) { return }
    try {
        $raw = [System.IO.File]::ReadAllText($subsPath, [System.Text.Encoding]::UTF8)
        if ([string]::IsNullOrWhiteSpace($raw)) { return }
        $parsed = $raw | ConvertFrom-Json
        if ($null -eq $parsed -or $null -eq $parsed.subscriptions) { return }
        foreach ($item in @($parsed.subscriptions)) {
            $sid = ([string]$item.id).Trim()
            if ([string]::IsNullOrWhiteSpace($sid)) { continue }
            $excl = New-Object System.Collections.ArrayList
            foreach ($ek in @($item.excluded_keys)) {
                if (-not [string]::IsNullOrWhiteSpace([string]$ek)) {
                    [void]$excl.Add(([string]$ek).Trim())
                }
            }
            $rawUris = New-Object System.Collections.ArrayList
            foreach ($ru in @($item.raw_uris)) {
                if (-not [string]::IsNullOrWhiteSpace([string]$ru)) {
                    [void]$rawUris.Add(([string]$ru).Trim())
                }
            }
            $subObj = @{
                id            = $sid
                name          = $(if ($item.name) { [string]$item.name } else { "Подписка" })
                url           = [string]$item.url
                updated_at    = [string]$item.updated_at
                excluded_keys = $excl
                raw_uris      = $rawUris
                nodes         = (New-Object System.Collections.ArrayList)
            }
            Rebuild-SubscriptionNodes $subObj $null
            [void]$script:subscriptions.Add($subObj)
        }
    } catch {
        Write-DaemonLog "WARNING: Failed loading subscriptions.json: $_"
    }
}

function Save-Subscriptions {
    try {
        $arr = New-Object System.Collections.ArrayList
        foreach ($sub in $script:subscriptions) {
            [void]$arr.Add([ordered]@{
                id            = [string]$sub.id
                name          = [string]$sub.name
                url           = [string]$sub.url
                updated_at    = [string]$sub.updated_at
                excluded_keys = @($sub.excluded_keys)
                raw_uris      = @($sub.raw_uris)
            })
        }
        $payloadObj = [ordered]@{
            subscriptions = $arr.ToArray()
        }
        $json = $payloadObj | ConvertTo-Json -Depth 8 -Compress
        [System.IO.File]::WriteAllText($subsPath, $json, $utf8NoBom)
        Set-AdminOnlyFileAcl $subsPath
    } catch {
        Write-DaemonLog "ERROR saving subscriptions.json: $_"
    }
}

function Get-MaskedUrl([string]$url) {
    if ([string]::IsNullOrWhiteSpace($url)) { return "" }
    try {
        $u = New-Object System.Uri($url)
        return "{0}://{1}/***" -f $u.Scheme, $u.Host
    } catch {
        return "https://***/"
    }
}

function Get-SubscriptionsJson {
    $subArr = New-Object System.Collections.ArrayList
    foreach ($sub in $script:subscriptions) {
        $nodeArr = New-Object System.Collections.ArrayList
        foreach ($n in $sub.nodes) {
            [void]$nodeArr.Add([ordered]@{
                id      = [string]$n.id
                key     = [string]$n.key
                name    = [string]$n.name
                scheme  = [string]$n.scheme
                host    = [string]$n.host
                port    = [int]$n.port
                country = [string]$n.country
                is_ru   = [bool]$n.is_ru
                rtt_ms  = [int]$n.rtt_ms
            })
        }
        [void]$subArr.Add([ordered]@{
            id             = [string]$sub.id
            name           = [string]$sub.name
            url_masked     = (Get-MaskedUrl ([string]$sub.url))
            updated_at     = [string]$sub.updated_at
            excluded_count = [int]$sub.excluded_keys.Count
            total_count    = [int]($sub.nodes.Count + $sub.excluded_keys.Count)
            nodes          = $nodeArr.ToArray()
        })
    }
    return ([ordered]@{ subscriptions = $subArr.ToArray() } | ConvertTo-Json -Depth 8 -Compress)
}

function Save-State {
    try {
        $b = { param([bool]$v) if ($v) { "true" } else { "false" } }
        $disc = Get-AppById "discord"
        if ($disc) { $script:state.discord_tun_enabled = [bool]$disc.enabled }
        $prof = Get-ActiveProfile
        $actProfId = if ($null -ne $prof) { [string]$prof.id } else { "" }
        $script:state.active_profile = $actProfId
        $prefProf = if ([string]::IsNullOrWhiteSpace([string]$script:state.preferred_profile)) { "auto" } else { [string]$script:state.preferred_profile }
        $ignoredArr = if ($script:state.ignored_exes) { [string[]]@($script:state.ignored_exes) } else { [string[]]@() }
        $custDirectArr = if ($script:state.custom_direct_domains) { [string[]]@($script:state.custom_direct_domains) } else { [string[]]@() }
        $custProxyArr = if ($script:state.custom_proxy_domains) { [string[]]@($script:state.custom_proxy_domains) } else { [string[]]@() }
        $netProfJson = Format-JsonStringMap $script:state.network_profiles
        $profEpoch = if ($script:state.profile_epoch) { [int]$script:state.profile_epoch } else { 3 }
        $json = '{{"autostart_vpn":{0},"discord_tun_enabled":{1},"bypass_ru":{2},"full_vpn":{11},"active_profile":"{3}","preferred_profile":"{4}","profile_epoch":{10},"apps":{5},"ignored_exes":{6},"custom_direct_domains":{7},"custom_proxy_domains":{8},"network_profiles":{9}}}' -f `
            (& $b ([bool]$script:state.autostart_vpn)),
            (& $b ([bool]$script:state.discord_tun_enabled)),
            (& $b ([bool]$script:state.bypass_ru)),
            (Escape-JsonAscii $actProfId),
            (Escape-JsonAscii $prefProf),
            (Format-AppsJson $script:state.apps),
            (Format-JsonStringArray $ignoredArr),
            (Format-JsonStringArray $custDirectArr),
            (Format-JsonStringArray $custProxyArr),
            $netProfJson,
            $profEpoch,
            (& $b ([bool]$script:state.full_vpn))
        [System.IO.File]::WriteAllText($statePath, $json, $utf8NoBom)
    } catch {
        Write-DaemonLog "ERROR: Failed to save state.json: $_"
    }
}

function Get-AllExistingShortcutTargets {
    $targets = @()
    $seen = @{}
    try {
        $wsh = New-Object -ComObject WScript.Shell
        foreach ($dir in (Get-ShortcutDirs)) {
            if (-not (Test-Path -LiteralPath $dir)) { continue }
            Get-ChildItem -LiteralPath $dir -Filter "*.lnk" -Recurse -ErrorAction SilentlyContinue | ForEach-Object {
                try {
                    $sc = $wsh.CreateShortcut($_.FullName)
                    $t = [string]$sc.TargetPath
                    if (-not [string]::IsNullOrWhiteSpace($t)) {
                        $t = $t.Trim().Trim('"')
                        if ($t -match '(?i)\\UnityMeshVPN\.exe$' -and ([string]$sc.Arguments -match '^--launch-proxy\s+\d+\s+\d+\s+"([^"]+)"')) {
                            $t = $Matches[1].Trim().Trim('"')
                        }
                        if ($t -match '\.exe$' -and (Test-Path -LiteralPath $t -PathType Leaf)) {
                            $low = $t.ToLowerInvariant()
                            if (-not $seen.ContainsKey($low)) {
                                $seen[$low] = $true
                                $targets += $t
                            }
                        }
                    }
                } catch {}
            }
        }
    } catch {}
    return $targets
}

function Get-InstalledUninstallHints {
    $hints = @()
    $seen = @{}
    $regPaths = @(
        "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*",
        "HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*"
    )
    Get-ChildItem "Registry::HKEY_USERS" -ErrorAction SilentlyContinue | Where-Object {
        $_.PSChildName -match '^S-1-5-21-' -and $_.PSChildName -notmatch '_Classes$'
    } | ForEach-Object {
        $regPaths += (Join-Path $_.PSPath "Software\Microsoft\Windows\CurrentVersion\Uninstall\*")
    }
    foreach ($rp in $regPaths) {
        try {
            Get-ItemProperty -Path $rp -ErrorAction SilentlyContinue | ForEach-Object {
                foreach ($cand in @([string]$_.DisplayIcon, [string]$_.InstallLocation)) {
                    if ([string]::IsNullOrWhiteSpace($cand)) { continue }
                    $clean = ($cand -replace ',\d+$', '').Trim().Trim('"')
                    if ($clean -match '(?i)(spotify|discord|serein|telegram|ayugram|kotatogram|unigram)') {
                        if ($clean -match '\.exe$' -and (Test-Path -LiteralPath $clean -PathType Leaf)) {
                            $low = $clean.ToLowerInvariant()
                            if (-not $seen.ContainsKey($low)) {
                                $seen[$low] = $true
                                $hints += $clean
                            }
                        } elseif (Test-Path -LiteralPath $clean -PathType Container) {
                            $low = $clean.ToLowerInvariant()
                            if (-not $seen.ContainsKey($low)) {
                                $seen[$low] = $true
                                $hints += $clean
                            }
                        }
                    }
                }
            }
        } catch {}
    }
    return $hints
}

function Sync-SpotifyPrefs {
    try {
        Get-ChildItem "C:\Users" -Directory -ErrorAction SilentlyContinue | ForEach-Object {
            $u = $_.FullName
            $prefPaths = @("$u\AppData\Roaming\Spotify\prefs")
            Get-ChildItem "$u\AppData\Local\Packages\SpotifyAB.SpotifyMusic_*\LocalState\Spotify\prefs" -ErrorAction SilentlyContinue | ForEach-Object {
                $prefPaths += $_.FullName
            }
            foreach ($spPrefs in $prefPaths) {
                $spDir = Split-Path -Parent $spPrefs
                if (-not (Test-Path -LiteralPath $spDir)) { continue }
                $lines = if (Test-Path -LiteralPath $spPrefs) { Get-Content -Path $spPrefs -Encoding UTF8 -ErrorAction SilentlyContinue } else { @() }
                if ($null -eq $lines) { $lines = @() }
                $hasAddr = ($lines -contains 'network.proxy.addr="127.0.0.1:10811@socks5"')
                $hasMode = ($lines -contains 'network.proxy.mode=4')
                if ($hasAddr -and $hasMode) { continue }
                $kept = @($lines | Where-Object { $_ -notmatch '^network\.proxy\.(addr|mode|type)=' })
                $kept += 'network.proxy.addr="127.0.0.1:10811@socks5"'
                $kept += 'network.proxy.mode=4'
                [System.IO.File]::WriteAllLines($spPrefs, [string[]]$kept, $utf8NoBom)
                Write-DaemonLog "Synced Spotify proxy prefs -> :10811 ($spPrefs)"
            }
        }
    } catch {}
}

function Remove-SpotifyProxyPrefs {
    try {
        Get-ChildItem "C:\Users" -Directory -ErrorAction SilentlyContinue | ForEach-Object {
            $u = $_.FullName
            $prefPaths = @("$u\AppData\Roaming\Spotify\prefs")
            Get-ChildItem "$u\AppData\Local\Packages\SpotifyAB.SpotifyMusic_*\LocalState\Spotify\prefs" -ErrorAction SilentlyContinue | ForEach-Object {
                $prefPaths += $_.FullName
            }
            foreach ($spPrefs in $prefPaths) {
                if (-not (Test-Path -LiteralPath $spPrefs)) { continue }
                $lines = Get-Content -LiteralPath $spPrefs -Encoding UTF8 -ErrorAction SilentlyContinue
                if ($null -eq $lines -or $lines.Count -eq 0) { continue }
                $kept = @($lines | Where-Object { $_ -notmatch '^network\.proxy\.(mode|addr|type)=.*(10808|10811)' -and $_ -notmatch '^network\.proxy\.mode=4$' })
                if ($kept.Count -ne $lines.Count) {
                    [System.IO.File]::WriteAllLines($spPrefs, [string[]]$kept, $utf8NoBom)
                    Write-DaemonLog "Cleaned Spotify proxy prefs: $spPrefs"
                }
            }
        }
    } catch {}
}

function Test-BuiltinAppInstalled([string]$appId, [string[]]$shortcutTargets, [string[]]$uninstallHints) {
    $userDirs = @(Get-ChildItem "C:\Users" -Directory -ErrorAction SilentlyContinue | ForEach-Object { $_.FullName })
    switch ($appId) {
        "spotify" {
            if (Get-Process -Name "Spotify" -ErrorAction SilentlyContinue) { return $true }
            foreach ($u in $userDirs) {
                if (Test-Path -LiteralPath "$u\AppData\Roaming\Spotify\Spotify.exe") { return $true }
                if (Test-Path -LiteralPath "$u\AppData\Local\Microsoft\WindowsApps\Spotify.exe") { return $true }
                if (Get-ChildItem "$u\AppData\Local\Packages\SpotifyAB.SpotifyMusic_*" -ErrorAction SilentlyContinue | Select-Object -First 1) { return $true }
            }
            foreach ($t in $shortcutTargets) {
                if ($t -match '(?i)\\Spotify\.exe$') { return $true }
            }
            foreach ($h in $uninstallHints) {
                if ($h -match '(?i)\\Spotify(\.exe)?$') { return $true }
            }
            return $false
        }
        "discord" {
            if (Get-Process -Name "Discord", "DiscordPTB", "DiscordCanary" -ErrorAction SilentlyContinue) { return $true }
            foreach ($u in $userDirs) {
                foreach ($sub in @("Discord", "DiscordPTB", "DiscordCanary")) {
                    $dir = "$u\AppData\Local\$sub"
                    if ((Test-Path -LiteralPath $dir) -and -not (Test-Path -LiteralPath "$dir\.dead")) {
                        $exe = Get-ChildItem "$dir\app-*\Discord*.exe" -File -ErrorAction SilentlyContinue | Select-Object -First 1
                        if ($exe) { return $true }
                    }
                }
            }
            foreach ($t in $shortcutTargets) {
                if ($t -match '(?i)\\Discord(PTB|Canary)?\.exe$') {
                    $pDir = Split-Path -Parent $t
                    $gpDir = if ($pDir) { Split-Path -Parent $pDir } else { "" }
                    if (-not ($gpDir -and (Test-Path -LiteralPath "$gpDir\.dead"))) {
                        return $true
                    }
                }
            }
            return $false
        }
        "serein" {
            if (Get-Process -Name "serein" -ErrorAction SilentlyContinue) { return $true }
            foreach ($u in $userDirs) {
                if (Test-Path -LiteralPath "$u\AppData\Local\Programs\Serein\serein.exe") { return $true }
            }
            if ($env:ProgramFiles -and (Test-Path -LiteralPath "$env:ProgramFiles\Serein\serein.exe")) { return $true }
            if (${env:ProgramFiles(x86)} -and (Test-Path -LiteralPath "${env:ProgramFiles(x86)}\Serein\serein.exe")) { return $true }
            foreach ($t in $shortcutTargets) {
                if ($t -match '(?i)\\serein\.exe$') { return $true }
            }
            foreach ($h in $uninstallHints) {
                if ($h -match '(?i)\\serein(\.exe)?$') { return $true }
            }
            return $false
        }
        "telegram" {
            if (Get-Process -Name "Telegram", "AyuGram", "Kotatogram", "Unigram" -ErrorAction SilentlyContinue) { return $true }
            foreach ($u in $userDirs) {
                if (Test-Path -LiteralPath "$u\AppData\Roaming\Telegram Desktop\Telegram.exe") { return $true }
                if (Test-Path -LiteralPath "$u\AppData\Local\Programs\Telegram Desktop\Telegram.exe") { return $true }
                if (Test-Path -LiteralPath "$u\AppData\Local\Microsoft\WindowsApps\Telegram.exe") { return $true }
                if (Get-ChildItem "$u\AppData\Local\Packages\TelegramMessengerLLP.TelegramDesktop_*" -ErrorAction SilentlyContinue | Select-Object -First 1) { return $true }
            }
            if ($env:ProgramFiles -and (Test-Path -LiteralPath "$env:ProgramFiles\Telegram Desktop\Telegram.exe")) { return $true }
            foreach ($t in $shortcutTargets) {
                if ($t -match '(?i)\\(Telegram|AyuGram|Kotatogram|Unigram)\.exe$') { return $true }
            }
            foreach ($h in $uninstallHints) {
                if ($h -match '(?i)\\Telegram Desktop\\?(Telegram\.exe)?$' -or $h -match '(?i)\\(AyuGram|Kotatogram|Unigram)\.exe$') { return $true }
            }
            return $false
        }
    }
    return $true
}

function Get-InstalledBuiltinApps([bool]$discFlag, $existingApps) {
    $scTargets = @(Get-AllExistingShortcutTargets)
    $unHints   = @(Get-InstalledUninstallHints)
    $defaults  = New-DefaultApps $discFlag
    $res = @()
    foreach ($def in $defaults) {
        $match = $null
        if ($existingApps) {
            $match = $existingApps | Where-Object { $_.id -eq $def.id } | Select-Object -First 1
        }
        $explicitExists = ($null -ne $match -and -not [string]::IsNullOrWhiteSpace([string]$match.exe) -and ([string]$match.exe -match '[\\/]') -and (Test-Path -LiteralPath ([string]$match.exe) -PathType Leaf))
        if ($explicitExists -or (Test-BuiltinAppInstalled $def.id $scTargets $unHints)) {
            if ($match) {
                $def.enabled = [bool]$match.enabled
                if ($explicitExists) { $def.exe = [string]$match.exe }
            }
            if ($def.id -eq "discord") { $script:state.discord_tun_enabled = [bool]$def.enabled }
            $res += $def
        }
    }
    return $res
}

function Load-State {
    $needsSave = $false
    $discFlag = $true
    $script:state.bypass_ru = $true
    $script:state.full_vpn = $false
    $allSubNodesInit = @(Get-AllSubscriptionNodes)
    $script:state.active_profile = if ($allSubNodesInit.Count -gt 0) { [string]$allSubNodesInit[0].id } else { "" }
    $script:state.preferred_profile = "auto"
    $script:state.profile_epoch = 3
    $script:state.ignored_exes = @()
    $script:state.custom_direct_domains = @()
    $script:state.custom_proxy_domains = @()
    $script:state.network_profiles = [ordered]@{}
    if (Test-Path $statePath) {
        try {
            $raw = Get-Content -Path $statePath -Raw -Encoding UTF8
            $obj = $raw | ConvertFrom-Json
            if ($null -ne $obj.autostart_vpn) { $script:state.autostart_vpn = [bool]$obj.autostart_vpn }
            if ($null -ne $obj.discord_tun_enabled) {
                $script:state.discord_tun_enabled = [bool]$obj.discord_tun_enabled
                $discFlag = [bool]$obj.discord_tun_enabled
            }
            if ($null -ne $obj.bypass_ru) {
                $script:state.bypass_ru = [bool]$obj.bypass_ru
            } else {
                $needsSave = $true
            }
            if ($null -ne $obj.full_vpn) {
                $script:state.full_vpn = [bool]$obj.full_vpn
            }
            $loadedEpoch = if ($null -ne $obj.profile_epoch) { [int]$obj.profile_epoch } else { 0 }
            $migratingEpoch = ($loadedEpoch -lt 3)
            $script:state.profile_epoch = 3
            if ($migratingEpoch) { $needsSave = $true }
            if ($null -ne $obj.preferred_profile -and -not [string]::IsNullOrWhiteSpace([string]$obj.preferred_profile)) {
                $candPref = ([string]$obj.preferred_profile).Trim()
                if ($candPref -eq "auto") {
                    $script:state.preferred_profile = "auto"
                } elseif ($candPref.StartsWith("sub_auto_") -and $null -ne (Get-SubscriptionById $candPref.Substring(9))) {
                    $script:state.preferred_profile = $candPref
                } else {
                    $foundPref = Get-ProfileById $candPref
                    if ($null -ne $foundPref) {
                        $script:state.preferred_profile = $candPref
                        $script:state.active_profile = $candPref
                    } else {
                        $script:state.preferred_profile = "auto"
                        $needsSave = $true
                    }
                }
            } else {
                $needsSave = $true
            }
            if ($null -ne $obj.active_profile -and -not [string]::IsNullOrWhiteSpace([string]$obj.active_profile)) {
                $candProf = ([string]$obj.active_profile).Trim()
                $foundActive = Get-ProfileById $candProf
                if ($null -ne $foundActive) {
                    if ($script:state.preferred_profile -eq "auto" -or $script:state.preferred_profile.StartsWith("sub_auto_")) {
                        $script:state.active_profile = $candProf
                    }
                } else {
                    $needsSave = $true
                }
            } else {
                if ($script:state.active_profile) { $needsSave = $true }
            }
            if ($null -ne $obj.ai_proxy_enabled) {
                $needsSave = $true
            }
            if ($null -ne $obj.ignored_exes) {
                $ign = @()
                foreach ($ix in @($obj.ignored_exes)) {
                    if (-not [string]::IsNullOrWhiteSpace([string]$ix)) {
                        $normIx = ([string]$ix).Trim().ToLowerInvariant()
                        if ($ign -notcontains $normIx) { $ign += $normIx }
                    }
                }
                $script:state.ignored_exes = $ign
            }
            if ($null -ne $obj.custom_direct_domains) {
                $script:state.custom_direct_domains = @(Parse-DomainInput $obj.custom_direct_domains)
            }
            if ($null -ne $obj.custom_proxy_domains) {
                $script:state.custom_proxy_domains = @(Parse-DomainInput $obj.custom_proxy_domains)
            }
            if ($null -ne $obj.network_profiles) {
                $loadedNetProfs = [ordered]@{}
                foreach ($prop in $obj.network_profiles.PSObject.Properties) {
                    $nk = ([string]$prop.Name).Trim()
                    $nv = ([string]$prop.Value).Trim()
                    if ([string]::IsNullOrWhiteSpace($nk) -or [string]::IsNullOrWhiteSpace($nv)) { $needsSave = $true; continue }
                    if ($null -ne (Get-ProfileById $nv)) {
                        $loadedNetProfs[$nk] = $nv
                        if ($loadedNetProfs.Count -ge 20) { break }
                    } else {
                        $needsSave = $true
                    }
                }
                $script:state.network_profiles = $loadedNetProfs
            }
            if ($null -ne $obj.apps) {
                $loaded = @()
                foreach ($item in @($obj.apps)) {
                    if ($null -eq $item -or [string]::IsNullOrWhiteSpace($item.id)) { continue }
                    $loaded += [ordered]@{
                        id          = [string]$item.id
                        name        = [string]$item.name
                        exe         = [string]$item.exe
                        mode        = if ($item.mode) { [string]$item.mode } else { "proxy_env" }
                        port        = if ($null -ne $item.port) { [int]$item.port } else { 0 }
                        http_port   = if ($null -ne $item.http_port) { [int]$item.http_port } else { 0 }
                        enabled     = if ($null -ne $item.enabled) { [bool]$item.enabled } else { $true }
                        builtin     = if ($null -ne $item.builtin) { [bool]$item.builtin } else { $false }
                        domains     = if ($null -ne $item.domains) { [string]$item.domains } else { "" }
                        extra_cidrs = if ($null -ne $item.extra_cidrs) { [string]$item.extra_cidrs } else { "" }
                    }
                }
                # Ensure ONLY installed built-ins exist in canonical order
                $final = @(Get-InstalledBuiltinApps $discFlag $loaded)
                if ($loaded.Count -ne $final.Count) {
                    $needsSave = $true
                } else {
                    foreach ($fItem in $final) {
                        $m = $loaded | Where-Object { $_.id -eq $fItem.id } | Select-Object -First 1
                        if (-not $m -or ([int]$m.port -ne [int]$fItem.port) -or ([int]$m.http_port -ne [int]$fItem.http_port)) {
                            $needsSave = $true
                            break
                        }
                    }
                }
                foreach ($custom in $loaded) {
                    $cLeaf = [System.IO.Path]::GetFileName([string]$custom.exe).ToLowerInvariant()
                    if (-not $custom.builtin -and ($custom.id -notin @("spotify", "discord", "serein", "telegram")) -and ($cLeaf -notin @("telegram.exe", "discord.exe", "serein.exe", "spotify.exe"))) {
                        $final += $custom
                    }
                }
                $script:state.apps = $final
            } else {
                $script:state.apps = @(Get-InstalledBuiltinApps $discFlag $null)
                $needsSave = $true
            }
        } catch {
            Write-DaemonLog "WARNING: Failed to parse state.json, using defaults: $_"
            $script:state.apps = @(Get-InstalledBuiltinApps $true $null)
            $needsSave = $true
        }
    } else {
        $script:state.apps = @(Get-InstalledBuiltinApps $true $null)
        $needsSave = $true
    }
    if ($needsSave) { Save-State }
}

function Sync-StartupApprovedState {
    $disabledInSa = $false
    Get-ChildItem "Registry::HKEY_USERS" -ErrorAction SilentlyContinue | Where-Object {
        $_.PSChildName -match '^S-1-5-21-' -and $_.PSChildName -notmatch '_Classes$'
    } | ForEach-Object {
        $saPath = Join-Path $_.PSPath "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"
        if (Test-Path $saPath) {
            $prop = Get-ItemProperty -Path $saPath -Name "UnityMeshVPN" -ErrorAction SilentlyContinue
            if ($prop -and ($prop.UnityMeshVPN -is [byte[]]) -and $prop.UnityMeshVPN.Length -gt 0) {
                if (([int]$prop.UnityMeshVPN[0] % 2) -eq 1) {
                    $disabledInSa = $true
                }
            }
        }
    }
    if ($disabledInSa -and $script:state.autostart_vpn) {
        $script:state.autostart_vpn = $false
        Save-State
        Write-DaemonLog "Detected UnityMeshVPN disabled in Windows StartupApproved; set autostart_vpn=false."
    }
}

$script:managedPolicyKeys = @(
    "HKLM:\SOFTWARE\Policies\Microsoft\Edge",
    "HKLM:\SOFTWARE\Policies\Google\Chrome",
    "HKLM:\SOFTWARE\Policies\BraveSoftware\Brave",
    "HKLM:\SOFTWARE\Policies\Vivaldi",
    "HKLM:\SOFTWARE\Policies\Chromium"
)

function Extract-ExeFromCommand([string]$cmd) {
    if ([string]::IsNullOrWhiteSpace($cmd)) { return "" }
    $t = $cmd.Trim()
    if ($t -match '^"([^"]+?\.exe)"') { return $Matches[1] }
    if ($t -match '^([^\s"]+?\.exe)\b') { return $Matches[1] }
    return ""
}

function Resolve-BrowserSpec([string]$exePath, [string]$fallbackName = "") {
    if ([string]::IsNullOrWhiteSpace($exePath)) { return $null }
    $clean = $exePath.Trim().Trim('"')
    if ($clean -match '(?i)(\\Tor Browser\\|iexplore\.exe$|msedgewebview2\.exe$)') { return $null }
    $leaf = [System.IO.Path]::GetFileName($clean).ToLowerInvariant()
    $low = $clean.ToLowerInvariant()

    if ($leaf -eq "zen.exe") {
        return @{ key="zen"; name="Zen Browser"; exe=$clean; mode="gecko"; policy_key=""; gecko_rel="zen\Profiles" }
    }
    if ($leaf -eq "msedge.exe") {
        return @{ key="msedge"; name="Microsoft Edge"; exe=$clean; mode="chromium_policy"; policy_key="HKLM:\SOFTWARE\Policies\Microsoft\Edge"; gecko_rel="" }
    }
    if ($leaf -eq "chrome.exe" -and $low -like "*\google\chrome*") {
        return @{ key="chrome"; name="Google Chrome"; exe=$clean; mode="chromium_policy"; policy_key="HKLM:\SOFTWARE\Policies\Google\Chrome"; gecko_rel="" }
    }
    if ($leaf -eq "brave.exe") {
        return @{ key="brave"; name="Brave Browser"; exe=$clean; mode="chromium_policy"; policy_key="HKLM:\SOFTWARE\Policies\BraveSoftware\Brave"; gecko_rel="" }
    }
    if ($leaf -eq "vivaldi.exe") {
        return @{ key="vivaldi"; name="Vivaldi"; exe=$clean; mode="chromium_policy"; policy_key="HKLM:\SOFTWARE\Policies\Vivaldi"; gecko_rel="" }
    }
    if ($leaf -eq "chromium.exe" -or $leaf -eq "thorium.exe" -or ($leaf -eq "chrome.exe" -and $low -like "*\chromium*")) {
        $disp = if ($leaf -eq "thorium.exe") { "Thorium" } else { "Chromium" }
        return @{ key="chromium"; name=$disp; exe=$clean; mode="chromium_policy"; policy_key="HKLM:\SOFTWARE\Policies\Chromium"; gecko_rel="" }
    }
    if ($leaf -eq "firefox.exe") {
        return @{ key="firefox"; name="Mozilla Firefox"; exe=$clean; mode="gecko"; policy_key=""; gecko_rel="Mozilla\Firefox\Profiles" }
    }
    if ($leaf -eq "librewolf.exe") {
        return @{ key="librewolf"; name="LibreWolf"; exe=$clean; mode="gecko"; policy_key=""; gecko_rel="librewolf\Profiles" }
    }
    if ($leaf -eq "waterfox.exe") {
        return @{ key="waterfox"; name="Waterfox"; exe=$clean; mode="gecko"; policy_key=""; gecko_rel="Waterfox\Profiles" }
    }
    if ($leaf -eq "floorp.exe") {
        return @{ key="floorp"; name="Floorp"; exe=$clean; mode="gecko"; policy_key=""; gecko_rel="Floorp\Profiles" }
    }
    if (($leaf -eq "opera.exe" -or $leaf -eq "launcher.exe") -and $low -like "*\opera gx*") {
        $dir = [System.IO.Path]::GetDirectoryName($clean)
        $lnch = if ($dir) { Join-Path $dir "launcher.exe" } else { "" }
        $canon = if ($lnch -and (Test-Path $lnch)) { $lnch } else { $clean }
        return @{ key="operagx"; name="Opera GX"; exe=$canon; mode="chromium_lnk"; policy_key=""; gecko_rel="" }
    }
    if (($leaf -eq "opera.exe" -or $leaf -eq "launcher.exe") -and $low -like "*\opera*") {
        $dir = [System.IO.Path]::GetDirectoryName($clean)
        $lnch = if ($dir) { Join-Path $dir "launcher.exe" } else { "" }
        $canon = if ($lnch -and (Test-Path $lnch)) { $lnch } else { $clean }
        return @{ key="opera"; name="Opera"; exe=$canon; mode="chromium_lnk"; policy_key=""; gecko_rel="" }
    }
    if ($leaf -eq "browser.exe" -and $low -like "*\yandexbrowser*") {
        return @{ key="yandex"; name="Yandex Browser"; exe=$clean; mode="chromium_lnk"; policy_key=""; gecko_rel="" }
    }
    if ($leaf -eq "arc.exe") {
        return @{ key="arc"; name="Arc"; exe=$clean; mode="chromium_lnk"; policy_key=""; gecko_rel="" }
    }
    if (-not [string]::IsNullOrWhiteSpace($fallbackName)) {
        return @{ key=$low; name=$fallbackName.Trim(); exe=$clean; mode="chromium_lnk"; policy_key=""; gecko_rel="" }
    }
    return $null
}

function Discover-InstalledBrowsers {
    $found = @()
    $seenKeys = @{}

    # 1. StartMenuInternet (HKLM, WOW6432Node, and per-user SID hives)
    $regRoots = @(
        "HKLM:\SOFTWARE\Clients\StartMenuInternet",
        "HKLM:\SOFTWARE\WOW6432Node\Clients\StartMenuInternet"
    )
    Get-ChildItem "Registry::HKEY_USERS" -ErrorAction SilentlyContinue | Where-Object {
        $_.PSChildName -match '^S-1-5-21-' -and $_.PSChildName -notmatch '_Classes$'
    } | ForEach-Object {
        $regRoots += (Join-Path $_.PSPath "Software\Clients\StartMenuInternet")
    }

    foreach ($root in $regRoots) {
        if (-not (Test-Path $root)) { continue }
        Get-ChildItem $root -ErrorAction SilentlyContinue | ForEach-Object {
            $dispName = [string](Get-ItemProperty $_.PSPath -ErrorAction SilentlyContinue).'(default)'
            $cmdPath = Join-Path $_.PSPath "shell\open\command"
            if (Test-Path $cmdPath) {
                $rawCmd = [string](Get-ItemProperty $cmdPath -ErrorAction SilentlyContinue).'(default)'
                $exe = Extract-ExeFromCommand $rawCmd
                if ($exe -and (Test-Path $exe)) {
                    $spec = Resolve-BrowserSpec $exe $dispName
                    if ($spec -and -not $seenKeys.ContainsKey($spec.key)) {
                        $seenKeys[$spec.key] = $true
                        $found += $spec
                    }
                }
            }
        }
    }

    # 2. Common per-machine and per-user install paths
    $candRel = @(
        "Microsoft\Edge\Application\msedge.exe",
        "Google\Chrome\Application\chrome.exe",
        "BraveSoftware\Brave-Browser\Application\brave.exe",
        "Vivaldi\Application\vivaldi.exe",
        "Chromium\Application\chrome.exe",
        "Thorium\Application\thorium.exe",
        "Mozilla Firefox\firefox.exe",
        "LibreWolf\librewolf.exe",
        "Waterfox\waterfox.exe",
        "Ablaze Floorp\floorp.exe",
        "Zen Browser\zen.exe",
        "Programs\Opera GX\launcher.exe",
        "Programs\Opera GX\opera.exe",
        "Programs\Opera\launcher.exe",
        "Programs\Opera\opera.exe",
        "Opera GX\launcher.exe",
        "Opera\launcher.exe",
        "Yandex\YandexBrowser\Application\browser.exe",
        "Programs\Vivaldi\Application\vivaldi.exe"
    )
    $roots = @()
    if ($env:ProgramFiles) { $roots += $env:ProgramFiles }
    if (${env:ProgramFiles(x86)}) { $roots += ${env:ProgramFiles(x86)} }
    Get-ChildItem "C:\Users" -Directory -ErrorAction SilentlyContinue | ForEach-Object {
        $u = $_.FullName
        $roots += "$u\AppData\Local"
        $roots += "$u\AppData\Roaming"
    }

    foreach ($r in $roots) {
        foreach ($rel in $candRel) {
            $p = Join-Path $r $rel
            if (Test-Path $p) {
                $spec = Resolve-BrowserSpec $p ""
                if ($spec -and -not $seenKeys.ContainsKey($spec.key)) {
                    $seenKeys[$spec.key] = $true
                    $found += $spec
                }
            }
        }
    }

    return $found
}

function Get-ShortcutDirs {
    $dirs = @(
        "C:\Users\Public\Desktop",
        "C:\ProgramData\Microsoft\Windows\Start Menu\Programs"
    )
    Get-ChildItem "C:\Users" -Directory -ErrorAction SilentlyContinue | ForEach-Object {
        $u = $_.FullName
        $dirs += "$u\Desktop"
        $dirs += "$u\AppData\Roaming\Microsoft\Windows\Start Menu\Programs"
        $dirs += "$u\AppData\Roaming\Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar"
    }
    return $dirs
}

function Test-SafeLocalAppExe([string]$exePath) {
    if ([string]::IsNullOrWhiteSpace($exePath)) { return $false }
    $clean = $exePath.Trim().Trim('"')
    if ($clean.StartsWith("\\") -or $clean.StartsWith("//")) { return $false }
    if ($clean -notmatch '^[A-Za-z]:\\') { return $false }
    if ($clean.EndsWith("\")) { return $false }
    try {
        $clean = [System.IO.Path]::GetFullPath($clean)
    } catch {
        return $false
    }
    if ($clean -notmatch '^[A-Za-z]:\\' -or $clean.EndsWith("\")) { return $false }
    $low = $clean.ToLowerInvariant()
    $winRoot = ([string]$env:SystemRoot).TrimEnd('\').ToLowerInvariant() + "\"
    $baseRoot = $base.TrimEnd('\').ToLowerInvariant() + "\"
    if ($low.StartsWith($winRoot) -or $low.StartsWith($baseRoot)) { return $false }
    return $true
}

function Test-IsChromiumApp([string]$exePath) {
    if (-not (Test-SafeLocalAppExe $exePath)) { return $false }
    try {
        $dir = [System.IO.Path]::GetDirectoryName($exePath.Trim().Trim('"'))
        if ([string]::IsNullOrWhiteSpace($dir) -or -not (Test-Path -LiteralPath $dir)) { return $false }
        foreach ($marker in @("chrome_elf.dll", "icudtl.dat", "resources.pak", "v8_context_snapshot.bin", "chrome_100_percent.pak")) {
            if (Test-Path -LiteralPath (Join-Path $dir $marker)) { return $true }
        }
    } catch {}
    return $false
}

function Scan-ExeForEcosystemDomains([string]$exePath) {
    $fs = $null
    try {
        if (-not (Test-SafeLocalAppExe $exePath)) { return $null }
        $clean = $exePath.Trim().Trim('"')
        if (-not (Test-Path -LiteralPath $clean -PathType Leaf)) { return $null }
        $fi = Get-Item -LiteralPath $clean -ErrorAction Stop
        if ($fi.Length -le 0 -or $fi.Length -gt 157286400) { return $null }

        $fs = [System.IO.File]::Open($clean, [System.IO.FileMode]::Open, [System.IO.FileAccess]::Read, [System.IO.FileShare]::ReadWrite)
        $chunkSize = 65536
        $overlap = 256
        $buf = New-Object byte[] ($chunkSize + $overlap)
        $tailLen = 0
        $totalRead = 0L
        $maxScan = 33554432L

        while ($totalRead -lt $maxScan) {
            $n = $fs.Read($buf, $tailLen, $chunkSize)
            if ($n -le 0) { break }
            $totalLen = $tailLen + $n
            $totalRead += $n
            $txt = [System.Text.Encoding]::ASCII.GetString($buf, 0, $totalLen)

            if ($txt.IndexOf("api.spotify.com", [System.StringComparison]::OrdinalIgnoreCase) -ge 0 -or
                $txt.IndexOf("apresolve.spotify.com", [System.StringComparison]::OrdinalIgnoreCase) -ge 0 -or
                $txt.IndexOf("i.scdn.co", [System.StringComparison]::OrdinalIgnoreCase) -ge 0) {
                return @{ domains = "spotify.com, scdn.co, spotifycdn.com, audio-ak-spotify-com.akamaized.net, lrclib.net"; is_discord_fork = $false; is_telegram_fork = $false }
            }
            if ($txt.IndexOf("gateway.discord.gg", [System.StringComparison]::OrdinalIgnoreCase) -ge 0 -or
                $txt.IndexOf("discordapp.com", [System.StringComparison]::OrdinalIgnoreCase) -ge 0) {
                return @{ domains = ($script:discordDomains -join ", "); is_discord_fork = $true; is_telegram_fork = $false }
            }
            if ($txt.IndexOf("api.openai.com", [System.StringComparison]::OrdinalIgnoreCase) -ge 0 -or
                $txt.IndexOf("chatgpt.com", [System.StringComparison]::OrdinalIgnoreCase) -ge 0) {
                return @{ domains = "chatgpt.com, openai.com, oaistatic.com, oaiusercontent.com, auth0.com"; is_discord_fork = $false; is_telegram_fork = $false }
            }
            if ($txt.IndexOf("api.anthropic.com", [System.StringComparison]::OrdinalIgnoreCase) -ge 0 -or
                $txt.IndexOf("claude.ai", [System.StringComparison]::OrdinalIgnoreCase) -ge 0) {
                return @{ domains = "claude.ai, anthropic.com"; is_discord_fork = $false; is_telegram_fork = $false }
            }
            if ($txt.IndexOf("api.twitch.tv", [System.StringComparison]::OrdinalIgnoreCase) -ge 0 -or
                $txt.IndexOf("jtvnw.net", [System.StringComparison]::OrdinalIgnoreCase) -ge 0) {
                return @{ domains = "twitch.tv, ttvnw.net, jtvnw.net, twitchcdn.net"; is_discord_fork = $false; is_telegram_fork = $false }
            }
            if ($txt.IndexOf("api.tidal.com", [System.StringComparison]::OrdinalIgnoreCase) -ge 0) {
                return @{ domains = "tidal.com, tidalhifi.com"; is_discord_fork = $false; is_telegram_fork = $false }
            }
            if ($txt.IndexOf("api.soundcloud.com", [System.StringComparison]::OrdinalIgnoreCase) -ge 0) {
                return @{ domains = "soundcloud.com, sndcdn.com"; is_discord_fork = $false; is_telegram_fork = $false }
            }
            if ($txt.IndexOf("api.deezer.com", [System.StringComparison]::OrdinalIgnoreCase) -ge 0) {
                return @{ domains = "deezer.com, dzcdn.net"; is_discord_fork = $false; is_telegram_fork = $false }
            }

            if ($totalLen -ge $overlap) {
                [System.Buffer]::BlockCopy($buf, $totalLen - $overlap, $buf, 0, $overlap)
                $tailLen = $overlap
            } else {
                $tailLen = $totalLen
            }
        }
    } catch {
    } finally {
        if ($null -ne $fs) { try { $fs.Dispose() } catch {} }
    }
    return $null
}

function Test-IsJetBrainsIde([string]$exePath) {
    if ([string]::IsNullOrWhiteSpace($exePath)) { return $false }
    $leaf = [System.IO.Path]::GetFileName($exePath.Trim().Trim('"')).ToLowerInvariant()
    return ($leaf -match '^(studio64|studio|idea64|idea|pycharm64|pycharm|webstorm64|webstorm|rider64|rider|clion64|clion|goland64|goland|phpstorm64|phpstorm|datagrip64|datagrip|rubymine64|rubymine)\.exe$')
}

$script:antigravityCoreDomains = @(
    "daily-cloudcode-pa.googleapis.com",
    "cloudcode-pa.googleapis.com",
    "generativelanguage.googleapis.com",
    "aicode.googleapis.com",
    "antigravity.google",
    "antigravity-unleash.goog",
    "codeassist.google.com",
    "ide-pa.googleapis.com",
    "oauth2.googleapis.com",
    "play.googleapis.com"
)

function Resolve-CustomAppPreset([string]$exePath) {
    if ([string]::IsNullOrWhiteSpace($exePath)) { return $null }
    $leaf = [System.IO.Path]::GetFileName($exePath.Trim().Trim('"')).ToLowerInvariant()
    switch -Regex ($leaf) {
        '^(studio64|studio)\.exe$' {
            return @{ domains = "dl.google.com, dl-ssl.google.com, android.com, developer.android.com, services.gradle.org, plugins.gradle.org, repo.maven.apache.org, repo1.maven.org, jcenter.bintray.com, jitpack.io, jetbrains.com, jb.gg, jetbrains.ai, generativelanguage.googleapis.com, firebaseml.googleapis.com, androidstudio-pa.googleapis.com"; is_discord_fork = $false; is_telegram_fork = $false }
        }
        '^(idea64|idea|pycharm64|pycharm|webstorm64|webstorm|rider64|rider|clion64|clion|goland64|goland|phpstorm64|phpstorm|datagrip64|datagrip|rubymine64|rubymine)\.exe$' {
            return @{ domains = "jetbrains.com, jb.gg, jetbrains.ai, api.jetbrains.ai, repo.maven.apache.org, services.gradle.org, plugins.gradle.org, github.com, api.github.com, raw.githubusercontent.com"; is_discord_fork = $false; is_telegram_fork = $false }
        }
        '^(vesktop|equibop|legcord|armcord|dorion)\.exe$|discord|serein' {
            return @{ domains = ($script:discordDomains -join ", "); is_discord_fork = $true; is_telegram_fork = $false }
        }
        '^spotube\.exe$' {
            return @{ domains = "spotify.com, scdn.co, spotifycdn.com, youtube.com, googlevideo.com, ytimg.com, music.youtube.com, googleapis.com"; is_discord_fork = $false; is_telegram_fork = $false }
        }
        'spoti' {
            return @{ domains = "spotify.com, scdn.co, spotifycdn.com, audio-ak-spotify-com.akamaized.net, spotifast.rocks, lrclib.net"; is_discord_fork = $false; is_telegram_fork = $false }
        }
        '^(youtubemusic|youtube music|ytmdesktop.*)\.exe$' {
            return @{ domains = "youtube.com, music.youtube.com, googlevideo.com, ytimg.com, googleusercontent.com, googleapis.com, ggpht.com"; is_discord_fork = $false; is_telegram_fork = $false }
        }
        '^(cider|applemusic)\.exe$' {
            return @{ domains = "apple.com, mzstatic.com"; is_discord_fork = $false; is_telegram_fork = $false }
        }
        '^tidal\.exe$' {
            return @{ domains = "tidal.com, tidalhifi.com"; is_discord_fork = $false; is_telegram_fork = $false }
        }
        '^deezer\.exe$' {
            return @{ domains = "deezer.com, dzcdn.net"; is_discord_fork = $false; is_telegram_fork = $false }
        }
        '^soundcloud\.exe$' {
            return @{ domains = "soundcloud.com, sndcdn.com"; is_discord_fork = $false; is_telegram_fork = $false }
        }
        '^nuclear\.exe$' {
            return @{ domains = "youtube.com, googlevideo.com, ytimg.com, soundcloud.com, bandcamp.com, last.fm"; is_discord_fork = $false; is_telegram_fork = $false }
        }
        '^(ayugram|kotatogram|unigram|64gram|materialgram)\.exe$' {
            return @{ domains = ($script:telegramDomains -join ", "); is_discord_fork = $false; is_telegram_fork = $true }
        }
        '^chatgpt\.exe$' {
            return @{ domains = "chatgpt.com, openai.com, oaistatic.com, oaiusercontent.com, auth0.com"; is_discord_fork = $false; is_telegram_fork = $false }
        }
        '^claude\.exe$' {
            return @{ domains = "claude.ai, anthropic.com"; is_discord_fork = $false; is_telegram_fork = $false }
        }
        '^notion\.exe$' {
            return @{ domains = "notion.so, notion.site, notion-static.com"; is_discord_fork = $false; is_telegram_fork = $false }
        }
        '^twitch\.exe$' {
            return @{ domains = "twitch.tv, ttvnw.net, jtvnw.net, twitchcdn.net"; is_discord_fork = $false; is_telegram_fork = $false }
        }
        '^slack\.exe$' {
            return @{ domains = "slack.com, slack-edge.com, slack-imgs.com"; is_discord_fork = $false; is_telegram_fork = $false }
        }
        '^whatsapp\.exe$' {
            return @{ domains = "whatsapp.com, whatsapp.net"; is_discord_fork = $false; is_telegram_fork = $false }
        }
        '^cursor\.exe$' {
            return @{ domains = "cursor.sh, cursor.com, openai.com, anthropic.com, googleapis.com"; is_discord_fork = $false; is_telegram_fork = $false }
        }
        '^antigravity\.exe$' {
            return @{ domains = ($script:antigravityCoreDomains -join ", "); is_discord_fork = $false; is_telegram_fork = $false }
        }
    }
    return (Scan-ExeForEcosystemDomains $exePath)
}

function Update-ProxyEnvShortcuts([string]$exePath, [int]$port, [int]$httpPort, [bool]$enable) {
    try {
        $cleanExe = $exePath.Trim().Trim('"')
        if ([string]::IsNullOrWhiteSpace($cleanExe)) { return }
        $guiExe = "$base\UnityMeshVPN.exe"
        if ($enable -and -not (Test-Path -LiteralPath $guiExe)) { return }
        $wsh = New-Object -ComObject WScript.Shell
        $appDir = [System.IO.Path]::GetDirectoryName($cleanExe)

        foreach ($dir in (Get-ShortcutDirs)) {
            if (-not (Test-Path -LiteralPath $dir)) { continue }
            Get-ChildItem -LiteralPath $dir -Filter "*.lnk" -Recurse -ErrorAction SilentlyContinue | ForEach-Object {
                try {
                    $sc = $wsh.CreateShortcut($_.FullName)
                    if ([string]::IsNullOrWhiteSpace($sc.TargetPath)) { continue }
                    $curTarget = $sc.TargetPath.Trim().Trim('"')
                    $curArgs = [string]$sc.Arguments

                    if ($enable) {
                        $isDirectMatch = [string]::Equals($curTarget, $cleanExe, [System.StringComparison]::OrdinalIgnoreCase)
                        $isWrappedMatch = ($curTarget -match '(?i)\\UnityMeshVPN\.exe$' -and $curArgs -match '^--launch-proxy\s+\d+\s+\d+\s+"([^"]+)"(?:\s+(.*))?$' -and [string]::Equals($Matches[1], $cleanExe, [System.StringComparison]::OrdinalIgnoreCase))
                        if (-not $isDirectMatch -and -not $isWrappedMatch) { continue }

                        $origArgs = if ($isWrappedMatch) {
                            if ($Matches.Count -ge 3 -and $Matches[2]) { $Matches[2].Trim() } else { "" }
                        } else {
                            $curArgs.Trim()
                        }
                        $desiredArgs = "--launch-proxy $port $httpPort `"$cleanExe`""
                        if (-not [string]::IsNullOrWhiteSpace($origArgs)) { $desiredArgs += " $origArgs" }

                        if (-not [string]::Equals($curTarget, $guiExe, [System.StringComparison]::OrdinalIgnoreCase) -or $curArgs -ne $desiredArgs) {
                            $sc.TargetPath = $guiExe
                            $sc.Arguments = $desiredArgs
                            if (-not [string]::IsNullOrWhiteSpace($appDir)) { $sc.WorkingDirectory = $appDir }
                            if (Test-Path -LiteralPath $cleanExe) { $sc.IconLocation = "$cleanExe,0" }
                            $sc.Save()
                            Write-DaemonLog "Wrapped shortcut with proxy launcher: $($_.FullName)"
                        }
                    } else {
                        if ($curTarget -match '(?i)\\UnityMeshVPN\.exe$' -and $curArgs -match '^--launch-proxy\s+\d+\s+\d+\s+"([^"]+)"(?:\s+(.*))?$') {
                            $wrappedTarget = $Matches[1].Trim().Trim('"')
                            if ([string]::Equals($wrappedTarget, $cleanExe, [System.StringComparison]::OrdinalIgnoreCase)) {
                                $origArgs = if ($Matches.Count -ge 3 -and $Matches[2]) { $Matches[2].Trim() } else { "" }
                                $sc.TargetPath = $wrappedTarget
                                $sc.Arguments = $origArgs
                                $wDir = [System.IO.Path]::GetDirectoryName($wrappedTarget)
                                if (-not [string]::IsNullOrWhiteSpace($wDir)) { $sc.WorkingDirectory = $wDir }
                                if (Test-Path -LiteralPath $wrappedTarget) { $sc.IconLocation = "$wrappedTarget,0" }
                                $sc.Save()
                                Write-DaemonLog "Restored shortcut from proxy launcher: $($_.FullName)"
                            }
                        }
                    }
                } catch {}
            }
        }
    } catch {
        Write-DaemonLog "WARNING: Proxy shortcut update error for ${exePath}: $_"
    }
}

function Update-BrowserShortcuts([string]$exePath, [int]$port, [bool]$enable) {
    try {
        $targetDir = [System.IO.Path]::GetDirectoryName($exePath)
        if ([string]::IsNullOrWhiteSpace($targetDir)) { return }
        $specTarget = Resolve-BrowserSpec $exePath ""
        $targetLeaf = [System.IO.Path]::GetFileName($exePath)
        $wsh = New-Object -ComObject WScript.Shell
        $flagArgs = "--proxy-server=`"socks5://127.0.0.1:$port`" --proxy-bypass-list=`"localhost;127.0.0.1;[::1];192.168.*;10.*;172.16.0.0/12;<local>`" --force-webrtc-ip-handling-policy=disable_non_proxied_udp"

        foreach ($dir in (Get-ShortcutDirs)) {
            if (-not (Test-Path $dir)) { continue }
            Get-ChildItem -Path $dir -Filter "*.lnk" -Recurse -ErrorAction SilentlyContinue | ForEach-Object {
                try {
                    $sc = $wsh.CreateShortcut($_.FullName)
                    if ([string]::IsNullOrWhiteSpace($sc.TargetPath)) { continue }
                    $scDir = [System.IO.Path]::GetDirectoryName($sc.TargetPath)
                    if (-not [string]::Equals($scDir, $targetDir, [System.StringComparison]::OrdinalIgnoreCase)) { continue }
                    if ($specTarget) {
                        $scSpec = Resolve-BrowserSpec $sc.TargetPath ""
                        if (-not $scSpec -or $scSpec.key -ne $specTarget.key) { continue }
                    } else {
                        $scLeaf = [System.IO.Path]::GetFileName($sc.TargetPath)
                        if (-not [string]::Equals($scLeaf, $targetLeaf, [System.StringComparison]::OrdinalIgnoreCase)) { continue }
                    }
                    $oldArgs = [string]$sc.Arguments
                    $cleaned = [regex]::Replace($oldArgs, '--proxy-server="socks5://127\.0\.0\.1:108\d\d"\s*', '')
                    $cleaned = [regex]::Replace($cleaned, '--proxy-bypass-list="[^"]*"\s*', '')
                    $cleaned = [regex]::Replace($cleaned, '--force-webrtc-ip-handling-policy=\S+\s*', '')
                    $cleaned = $cleaned.Trim()
                    $newArgs = if ($enable) {
                        if ($cleaned) { "$cleaned $flagArgs" } else { $flagArgs }
                    } else {
                        $cleaned
                    }
                    if ($newArgs -ne $oldArgs) {
                        $sc.Arguments = $newArgs
                        $sc.Save()
                        Write-DaemonLog "Updated shortcut ($enable): $($_.FullName)"
                    }
                } catch {}
            }
        }
    } catch {
        Write-DaemonLog "WARNING: Shortcut update error for ${exePath}: $_"
    }
}

function Clean-GeckoPrefsJs([string]$profDir) {
    try {
        $prefsJs = Join-Path $profDir "prefs.js"
        if (-not (Test-Path -LiteralPath $prefsJs -PathType Leaf)) { return }
        $raw = [System.IO.File]::ReadAllText($prefsJs, $utf8NoBom)
        if ([string]::IsNullOrEmpty($raw)) { return }
        if (($raw -notmatch 'network\.proxy\.socks",\s*"127\.0\.0\.1"') -or ($raw -notmatch 'network\.proxy\.socks_port",\s*108\d\d')) {
            return
        }
        $lines = Get-Content -LiteralPath $prefsJs -Encoding UTF8 -ErrorAction SilentlyContinue
        if ($null -eq $lines) { return }
        $kept = @($lines | Where-Object {
            $_ -notmatch '^user_pref\("network\.proxy\.(type|socks|socks_port|socks_version|socks_remote_dns|no_proxies_on)"' -and
            $_ -notmatch '^user_pref\("media\.peerconnection\.ice\.(default_address_only|no_host|proxy_only_if_behind_proxy)"' -and
            $_ -notmatch '^user_pref\("network\.trr\.mode"'
        })
        if ($kept.Count -ne $lines.Count) {
            [System.IO.File]::WriteAllLines($prefsJs, [string[]]$kept, $utf8NoBom)
            Write-DaemonLog "Cleaned UnityMeshVPN lines from Gecko prefs.js: $prefsJs"
        }
    } catch {}
}

function Update-GeckoProfiles([string]$geckoRel, [int]$port, [bool]$enable, [bool]$isZenBuiltin, [switch]$ResetToSystem) {
    if ([string]::IsNullOrWhiteSpace($geckoRel)) { return }
    Get-ChildItem "C:\Users" -Directory -ErrorAction SilentlyContinue | ForEach-Object {
        $profRoot = Join-Path $_.FullName ("AppData\Roaming\" + $geckoRel)
        if (-not (Test-Path $profRoot)) { return }
        Get-ChildItem -Path $profRoot -Directory -ErrorAction SilentlyContinue | ForEach-Object {
            try {
                $profDir = $_.FullName
                $userJs = Join-Path $profDir "user.js"
                $existing = if (Test-Path $userJs) { Get-Content -Path $userJs -Raw -Encoding UTF8 -ErrorAction SilentlyContinue } else { "" }
                if ($null -eq $existing) { $existing = "" }
                if ($isZenBuiltin -and $enable -and ($existing -match 'network\.proxy\.socks_port",\s*10808') -and ($existing -match 'media\.peerconnection\.ice\.proxy_only_if_behind_proxy')) {
                    return
                }
                $cleaned = [regex]::Replace($existing, '(?s)\r?\n?// --- UnityMeshVPN Start ---.*?// --- UnityMeshVPN End ---\r?\n?', "`r`n")
                $cleaned = $cleaned.Trim("`r", "`n")
                if ($enable -and $port -gt 0) {
                    $prefix = if (-not [string]::IsNullOrEmpty($cleaned)) { $cleaned + "`r`n" } else { "" }
                    $block =
                        "// --- UnityMeshVPN Start ---`r`n" +
                        "user_pref(`"network.proxy.type`", 1);`r`n" +
                        "user_pref(`"network.proxy.socks`", `"127.0.0.1`");`r`n" +
                        "user_pref(`"network.proxy.socks_port`", $port);`r`n" +
                        "user_pref(`"network.proxy.socks_version`", 5);`r`n" +
                        "user_pref(`"network.proxy.socks_remote_dns`", true);`r`n" +
                        "user_pref(`"network.proxy.no_proxies_on`", `"localhost, 127.0.0.1, 192.168.0.0/16, 10.0.0.0/8`");`r`n" +
                        "user_pref(`"media.peerconnection.ice.default_address_only`", true);`r`n" +
                        "user_pref(`"media.peerconnection.ice.no_host`", true);`r`n" +
                        "user_pref(`"media.peerconnection.ice.proxy_only_if_behind_proxy`", true);`r`n" +
                        "user_pref(`"network.trr.mode`", 5);`r`n" +
                        "// --- UnityMeshVPN End ---`r`n"
                    $targetContent = $prefix + $block
                    if ($targetContent -ne $existing) {
                        [System.IO.File]::WriteAllText($userJs, $targetContent, $utf8NoBom)
                        Write-DaemonLog "Configured Gecko user.js (port=$port): $userJs"
                    }
                } else {
                    Clean-GeckoPrefsJs $profDir
                    if (Test-Path $userJs) {
                        if ([string]::IsNullOrWhiteSpace($cleaned)) {
                            Remove-Item -Path $userJs -Force -ErrorAction SilentlyContinue
                            Write-DaemonLog "Removed UnityMeshVPN Gecko user.js: $userJs"
                        } elseif ($cleaned -ne $existing.Trim("`r", "`n") -or $existing.Contains("// --- UnityMeshVPN Start ---")) {
                            [System.IO.File]::WriteAllText($userJs, ($cleaned + "`r`n"), $utf8NoBom)
                            Write-DaemonLog "Cleaned UnityMeshVPN block from Gecko user.js: $userJs"
                        }
                    }
                }
            } catch {
                Write-DaemonLog "WARNING: Update-GeckoProfiles error in $($_.FullName): $_"
            }
        }
    }
}

function Apply-BrowserAutoConfig($app) {
    if ($null -eq $app -or [int]$app.port -le 0) { return }
    $spec = Resolve-BrowserSpec ([string]$app.exe) ""
    if ($null -eq $spec) {
        if (-not [bool]$app.builtin) {
            if ($app.mode -eq "chromium" -or (Test-IsChromiumApp ([string]$app.exe))) {
                Update-BrowserShortcuts ([string]$app.exe) ([int]$app.port) $true
            } elseif ($app.mode -eq "proxy_env" -and [int]$app.port -gt 0 -and [int]$app.http_port -gt 0) {
                if (Test-IsJetBrainsIde ([string]$app.exe)) {
                    Update-ProxyEnvShortcuts ([string]$app.exe) 0 0 $false
                } else {
                    Update-ProxyEnvShortcuts ([string]$app.exe) ([int]$app.port) ([int]$app.http_port) $true
                }
            }
        }
        return
    }

    if ($spec.mode -eq "chromium_policy" -and -not [string]::IsNullOrWhiteSpace($spec.policy_key)) {
        try {
            if (-not (Test-Path $spec.policy_key)) {
                New-Item -Path $spec.policy_key -Force | Out-Null
            }
            $desired = '{"ProxyMode":"fixed_servers","ProxyServer":"socks5://127.0.0.1:' + ([int]$app.port) + '","ProxyBypassList":"localhost,127.0.0.1,192.168.0.0/16,10.0.0.0/8,172.16.0.0/12,<local>"}'
            $curObj = Get-ItemProperty -Path $spec.policy_key -Name "ProxySettings" -ErrorAction SilentlyContinue
            $curVal = if ($curObj) { [string]$curObj.ProxySettings } else { "" }
            if ($curVal -ne $desired) {
                Set-ItemProperty -Path $spec.policy_key -Name "ProxySettings" -Value $desired -Type String -ErrorAction Stop
                Write-DaemonLog "Set Chromium policy ProxySettings ($($spec.name) -> socks5://127.0.0.1:$($app.port))"
            }
            if ($spec.key -eq "msedge") {
                $curEdgeRtc = Get-ItemProperty -Path $spec.policy_key -Name "WebRtcLocalhostIpHandling" -ErrorAction SilentlyContinue
                if (-not $curEdgeRtc -or [string]$curEdgeRtc.WebRtcLocalhostIpHandling -ne "disable_non_proxied_udp") {
                    Set-ItemProperty -Path $spec.policy_key -Name "WebRtcLocalhostIpHandling" -Value "disable_non_proxied_udp" -Type String -ErrorAction SilentlyContinue
                }
            } else {
                $curRtcObj = Get-ItemProperty -Path $spec.policy_key -Name "WebRtcIPHandling" -ErrorAction SilentlyContinue
                if (-not $curRtcObj -or [string]$curRtcObj.WebRtcIPHandling -ne "disable_non_proxied_udp") {
                    Set-ItemProperty -Path $spec.policy_key -Name "WebRtcIPHandling" -Value "disable_non_proxied_udp" -Type String -ErrorAction SilentlyContinue
                }
            }
            $curDohObj = Get-ItemProperty -Path $spec.policy_key -Name "DnsOverHttpsMode" -ErrorAction SilentlyContinue
            if (-not $curDohObj -or [string]$curDohObj.DnsOverHttpsMode -ne "off") {
                Set-ItemProperty -Path $spec.policy_key -Name "DnsOverHttpsMode" -Value "off" -Type String -ErrorAction SilentlyContinue
            }
        } catch {
            Write-DaemonLog "ERROR setting Chromium policy for $($spec.name): $_"
        }
    } elseif ($spec.mode -eq "gecko") {
        Update-GeckoProfiles $spec.gecko_rel ([int]$app.port) $true ($app.id -eq "zen")
    } elseif ($spec.mode -eq "chromium_lnk") {
        Update-BrowserShortcuts $spec.exe ([int]$app.port) $true
    }
}

function Remove-BrowserAutoConfig($app) {
    if ($null -eq $app) { return }
    $spec = Resolve-BrowserSpec ([string]$app.exe) ""
    if ($null -eq $spec) {
        if (-not [bool]$app.builtin) {
            if ($app.mode -eq "chromium" -or (Test-IsChromiumApp ([string]$app.exe))) {
                Update-BrowserShortcuts ([string]$app.exe) 0 $false
            } elseif ($app.mode -eq "proxy_env") {
                Update-ProxyEnvShortcuts ([string]$app.exe) 0 0 $false
            }
        }
        return
    }

    if ($spec.mode -eq "chromium_policy" -and -not [string]::IsNullOrWhiteSpace($spec.policy_key)) {
        try {
            $curObj = Get-ItemProperty -Path $spec.policy_key -Name "ProxySettings" -ErrorAction SilentlyContinue
            if ($curObj -and ([string]$curObj.ProxySettings -match '127\.0\.0\.1:108\d\d')) {
                Remove-ItemProperty -Path $spec.policy_key -Name "ProxySettings" -ErrorAction SilentlyContinue
                Remove-ItemProperty -Path $spec.policy_key -Name "WebRtcIPHandling" -ErrorAction SilentlyContinue
                Remove-ItemProperty -Path $spec.policy_key -Name "WebRtcLocalhostIpHandling" -ErrorAction SilentlyContinue
                Remove-ItemProperty -Path $spec.policy_key -Name "DnsOverHttpsMode" -ErrorAction SilentlyContinue
                Write-DaemonLog "Removed Chromium policy ProxySettings (+WebRTC/DoH) for $($spec.name)"
            }
        } catch {}
    } elseif ($spec.mode -eq "gecko") {
        Update-GeckoProfiles $spec.gecko_rel 0 $false $false
    } elseif ($spec.mode -eq "chromium_lnk") {
        Update-BrowserShortcuts $spec.exe 0 $false
    }
}

function Remove-AllManagedChromiumPolicies {
    foreach ($pk in $script:managedPolicyKeys) {
        try {
            $curObj = Get-ItemProperty -Path $pk -Name "ProxySettings" -ErrorAction SilentlyContinue
            if ($curObj -and ([string]$curObj.ProxySettings -match '127\.0\.0\.1:108\d\d')) {
                Remove-ItemProperty -Path $pk -Name "ProxySettings" -ErrorAction SilentlyContinue
                Remove-ItemProperty -Path $pk -Name "WebRtcIPHandling" -ErrorAction SilentlyContinue
                Remove-ItemProperty -Path $pk -Name "WebRtcLocalhostIpHandling" -ErrorAction SilentlyContinue
                Remove-ItemProperty -Path $pk -Name "DnsOverHttpsMode" -ErrorAction SilentlyContinue
                Write-DaemonLog "Cleaned ProxySettings (+WebRTC/DoH) policy: $pk"
            }
        } catch {}
    }
}

function Remove-AllManagedWebViewProxyPolicies {
    $wvKey = "HKLM:\SOFTWARE\Policies\Microsoft\Edge\WebView2\AdditionalBrowserArguments"
    try {
        if (-not (Test-Path -LiteralPath $wvKey)) { return }
        $curItem = Get-Item -LiteralPath $wvKey -ErrorAction SilentlyContinue
        if ($curItem) {
            foreach ($propName in @($curItem.GetValueNames())) {
                if ([string]::IsNullOrWhiteSpace($propName)) { continue }
                $curVal = [string]$curItem.GetValue($propName)
                if ($curVal -match '^--proxy-server=http://127\.0\.0\.1:10[89]\d\d$') {
                    Remove-ItemProperty -LiteralPath $wvKey -Name $propName -ErrorAction SilentlyContinue
                }
            }
        }
    } catch {}
}

function Suspend-AllProxyHooks {
    Remove-AllManagedChromiumPolicies
    Remove-AllManagedWebViewProxyPolicies
    Remove-SpotifyProxyPrefs
    foreach ($a in $script:state.apps) {
        $spec = Resolve-BrowserSpec ([string]$a.exe) ""
        if ($spec) {
            if ($spec.mode -eq "gecko") {
                Update-GeckoProfiles $spec.gecko_rel 0 $false $false
            } elseif ($spec.mode -eq "chromium_lnk") {
                Update-BrowserShortcuts $spec.exe 0 $false
            }
        } elseif (-not [bool]$a.builtin) {
            if ($a.mode -eq "chromium" -or (Test-IsChromiumApp ([string]$a.exe))) {
                Update-BrowserShortcuts ([string]$a.exe) 0 $false
            } elseif ($a.mode -eq "proxy_env") {
                Update-ProxyEnvShortcuts ([string]$a.exe) 0 0 $false
            }
        }
    }
}

function Apply-AllEnabledProxyHooks {
    foreach ($a in $script:state.apps) {
        if ([bool]$a.enabled) {
            Apply-BrowserAutoConfig $a
        } else {
            Remove-BrowserAutoConfig $a
        }
    }
    $spApp = Get-AppById "spotify"
    if ($null -ne $spApp -and [bool]$spApp.enabled) {
        Sync-SpotifyPrefs
    } else {
        Remove-SpotifyProxyPrefs
    }
    Sync-WebViewProxyPolicies
}

function Sync-InstalledBrowsers([switch]$ClearIgnored) {
    $changed = $false
    if ($ClearIgnored -and $script:state.ignored_exes.Count -gt 0) {
        $script:state.ignored_exes = @()
        $changed = $true
    }

    # Sync installed built-in apps (remove uninstalled ones, add newly installed ones)
    $disc = Get-AppById "discord"
    $discFlag = if ($null -ne $disc) { [bool]$disc.enabled } else { [bool]$script:state.discord_tun_enabled }
    $desiredBuiltins = @(Get-InstalledBuiltinApps $discFlag $script:state.apps)
    $oldBuiltins = @($script:state.apps | Where-Object { [bool]$_.builtin })
    $oldIds = @($oldBuiltins | ForEach-Object { [string]$_.id })
    $newIds = @($desiredBuiltins | ForEach-Object { [string]$_.id })
    if (($oldIds -join ',') -ne ($newIds -join ',')) {
        $customApps = @($script:state.apps | Where-Object { -not [bool]$_.builtin })
        $script:state.apps = @($desiredBuiltins) + @($customApps)
        $changed = $true
        Write-DaemonLog "Synced installed built-in apps: [$($oldIds -join ',')] -> [$($newIds -join ',')]"
    }

    # Upgrade existing apps if they match a known browser spec, Chromium layout, or empty preset domains
    foreach ($a in $script:state.apps) {
        $sp = Resolve-BrowserSpec ([string]$a.exe) ""
        if ($sp -and $a.mode -ne $sp.mode) {
            $a.mode = $sp.mode
            $changed = $true
        } elseif (-not $sp -and -not [bool]$a.builtin -and $a.mode -eq "proxy_env" -and (Test-IsChromiumApp ([string]$a.exe))) {
            $a.mode = "chromium"
            $changed = $true
        }
        if (-not $sp -and -not [bool]$a.builtin -and [string]::IsNullOrWhiteSpace([string]$a.domains)) {
            $pr = Resolve-CustomAppPreset ([string]$a.exe)
            if ($pr -and -not [string]::IsNullOrWhiteSpace([string]$pr.domains)) {
                $a.domains = [string]$pr.domains
                $changed = $true
                Write-DaemonLog "Backfilled preset domains for custom app '$($a.name)'"
            }
        }
    }

    $discovered = Discover-InstalledBrowsers
    foreach ($spec in $discovered) {
        $normExe = $spec.exe.ToLowerInvariant()
        if (-not $ClearIgnored -and ($script:state.ignored_exes -contains $normExe)) {
            continue
        }

        $exists = $false
        foreach ($a in $script:state.apps) {
            $aLow = ([string]$a.exe).Trim().ToLowerInvariant()
            $aSpec = Resolve-BrowserSpec ([string]$a.exe) ""
            if ($aLow -eq $normExe -or ($aSpec -and $aSpec.key -eq $spec.key)) {
                $exists = $true
                break
            }
        }
        if ($exists) { continue }

        $used10808 = $false
        foreach ($exA in $script:state.apps) { if ([int]$exA.port -eq 10808) { $used10808 = $true } }
        if ($spec.key -eq "zen" -and -not $used10808) {
            $port = 10808
            $httpPort = 10809
        } else {
            $port = Allocate-CustomPort
            if ($port -le 0) {
                Write-DaemonLog "WARNING: Port pool exhausted while syncing browser '$($spec.name)'; skipping."
                continue
            }
            $httpPort = $port + 100
        }
        $safeKey = ($spec.key -replace '[^a-z0-9_-]', '')
        if ([string]::IsNullOrWhiteSpace($safeKey)) { $safeKey = "custom" }
        $newId = "browser-" + $safeKey
        if ($null -ne (Get-AppById $newId)) {
            $newId = "browser-" + $safeKey + "-" + [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
        }

        $newApp = [ordered]@{
            id          = $newId
            name        = $spec.name
            exe         = $spec.exe
            mode        = $spec.mode
            port        = $port
            http_port   = $httpPort
            enabled     = $true
            builtin     = $false
            domains     = ""
            extra_cidrs = ""
        }
        $script:state.apps = @($script:state.apps) + @($newApp)
        $changed = $true
        Write-DaemonLog "Auto-discovered browser: id=$newId name='$($spec.name)' exe='$($spec.exe)' mode=$($spec.mode) port=$port"
    }

    if ($changed) {
        Save-State
    }

    Sync-AppProxyShieldPorts
    Apply-AllEnabledProxyHooks

    return $changed
}

function Sync-AppProxyShieldPorts {
    $seen = @{}
    $listenList = New-Object System.Collections.Generic.List[int]
    $backendList = New-Object System.Collections.Generic.List[int]
    $socksList = New-Object System.Collections.Generic.List[bool]
    $strictList = New-Object System.Collections.Generic.List[bool]

    $seen[10808] = $true
    $listenList.Add(10808)
    $backendList.Add(20808)
    $socksList.Add($true)
    $strictList.Add($false)

    $seen[10812] = $true
    $listenList.Add(10812)
    $backendList.Add(20812)
    $socksList.Add($true)
    $strictList.Add($true)

    foreach ($a in $script:state.apps) {
        $p = [int]$a.port
        if ($p -gt 0 -and (-not $seen.ContainsKey($p))) {
            $seen[$p] = $true
            $listenList.Add($p)
            $backendList.Add($p + 10000)
            $socksList.Add($true)
            $strictList.Add($false)
        }
        $hp = [int]$a.http_port
        if ($hp -gt 0 -and (-not $seen.ContainsKey($hp))) {
            $seen[$hp] = $true
            $listenList.Add($hp)
            $backendList.Add($hp + 10000)
            $socksList.Add($false)
            $strictList.Add($false)
        }
    }

    try {
        $prevCount = [UnityMeshAppProxyShield]::ListeningPortCount
        $newCount = [UnityMeshAppProxyShield]::SyncPorts($listenList.ToArray(), $backendList.ToArray(), $socksList.ToArray(), $strictList.ToArray())
        if ($newCount -ne $prevCount) {
            Write-DaemonLog "Synced AppProxyShield ports ($newCount listening: $($listenList.ToArray() -join ','))"
        }
    } catch {
        Write-DaemonLog "WARNING: Sync-AppProxyShieldPorts failed: $_"
    }
}

function Sync-WebViewProxyPolicies {
    $wvKey = "HKLM:\SOFTWARE\Policies\Microsoft\Edge\WebView2\AdditionalBrowserArguments"
    $wvMap = @{}
    $tgApp = Get-AppById "telegram"
    if ($null -ne $tgApp -and [bool]$tgApp.enabled) {
        $wvMap["Telegram.exe"]   = "--proxy-server=http://127.0.0.1:10816"
        $wvMap["AyuGram.exe"]    = "--proxy-server=http://127.0.0.1:10816"
        $wvMap["Kotatogram.exe"] = "--proxy-server=http://127.0.0.1:10816"
    }
    $serApp = Get-AppById "serein"
    if ($null -ne $serApp -and [bool]$serApp.enabled) {
        $wvMap["serein.exe"] = "--proxy-server=http://127.0.0.1:10818"
    }
    foreach ($a in $script:state.apps) {
        if (-not [bool]$a.builtin -and [bool]$a.enabled -and [int]$a.http_port -gt 0) {
            $leaf = [System.IO.Path]::GetFileName([string]$a.exe)
            if (-not [string]::IsNullOrWhiteSpace($leaf) -and (($a.mode -in @("proxy_env", "chromium", "serein_tun")) -or ($leaf -match '(?i)serein'))) {
                $wvMap[$leaf] = "--proxy-server=http://127.0.0.1:" + ([int]$a.http_port)
            }
        }
    }
    try {
        if (-not (Test-Path -LiteralPath $wvKey)) {
            if ($wvMap.Count -eq 0) { return }
            New-Item -Path $wvKey -Force | Out-Null
        }
        $updated = $false
        $curItem = Get-Item -LiteralPath $wvKey -ErrorAction SilentlyContinue
        if ($curItem) {
            foreach ($propName in @($curItem.GetValueNames())) {
                if ([string]::IsNullOrWhiteSpace($propName)) { continue }
                $curVal = [string]$curItem.GetValue($propName)
                if ($curVal -match '^--proxy-server=http://127\.0\.0\.1:10[89]\d\d$' -and (-not $wvMap.ContainsKey($propName))) {
                    Remove-ItemProperty -LiteralPath $wvKey -Name $propName -ErrorAction SilentlyContinue
                    $updated = $true
                }
            }
        }
        foreach ($exeName in $wvMap.Keys) {
            $argVal = $wvMap[$exeName]
            $curObj = Get-ItemProperty -LiteralPath $wvKey -Name $exeName -ErrorAction SilentlyContinue
            $curVal = if ($curObj) { [string]$curObj.$exeName } else { "" }
            if ($curVal -ne $argVal) {
                Set-ItemProperty -LiteralPath $wvKey -Name $exeName -Value $argVal -Type String -Force
                $updated = $true
            }
        }
        if ($updated) {
            Write-DaemonLog "Synced Edge WebView2 proxy policies ($($wvMap.Count) managed app(s))"
        }
    } catch {
        Write-DaemonLog "WARNING: Failed syncing Edge WebView2 proxy policies: $_"
    }
}

function Sync-TelegramWebViewPolicy {
    Sync-WebViewProxyPolicies
}

function Parse-CleanDomains([string]$rawDomains) {
    $res = @()
    if ([string]::IsNullOrWhiteSpace($rawDomains)) { return $res }
    $tokens = $rawDomains -split '[,\s;]+'
    foreach ($t in $tokens) {
        $d = $t.Trim().ToLowerInvariant()
        $d = $d -replace '^https?://', ''
        $d = $d -replace '/.*$', ''
        $d = $d -replace ':\d+$', ''
        $d = $d.TrimStart('.').Trim()
        if ($d -match '^[a-z0-9-]+(\.[a-z0-9-]+)+$') {
            if ($res -notcontains $d) { $res += $d }
        }
    }
    return $res
}

function Parse-DomainInput($val) {
    if ($null -eq $val) { return @() }
    if ($val -is [string]) {
        return @(Parse-CleanDomains $val)
    }
    $joined = (@($val) | ForEach-Object { [string]$_ }) -join ","
    return @(Parse-CleanDomains $joined)
}

function Get-AntigravityMcpDomains {
    $res = @()
    $blocked = @{
        "localhost"                        = $true
        "cloudcode-pa.googleapis.com"      = $true
        "daily-cloudcode-pa.googleapis.com"= $true
        "aicode.googleapis.com"            = $true
        "googleapis.com"                   = $true
        "google.com"                       = $true
    }
    try {
        Get-ChildItem "C:\Users" -Directory -ErrorAction SilentlyContinue | ForEach-Object {
            $mcpPath = Join-Path $_.FullName ".gemini\config\mcp_config.json"
            if (-not (Test-Path -LiteralPath $mcpPath -PathType Leaf)) { return }
            $raw = [System.IO.File]::ReadAllText($mcpPath, [System.Text.Encoding]::UTF8)
            if ([string]::IsNullOrWhiteSpace($raw)) { return }
            $urlMatches = [regex]::Matches($raw, 'https?://([a-zA-Z0-9.-]+)')
            foreach ($m in $urlMatches) {
                $cand = $m.Groups[1].Value
                foreach ($d in @(Parse-CleanDomains $cand)) {
                    if ($blocked.ContainsKey($d)) { continue }
                    if ($d -match '^(127\.|10\.|192\.168\.|\d+\.\d+\.\d+\.\d+$)') { continue }
                    if ($d -match '^172\.(1[6-9]|2\d|3[01])\.') { continue }
                    if ($res -notcontains $d) { $res += $d }
                }
            }
        }
    } catch {}
    return @($res)
}

$script:cachedExternalNrptSet = @{}
$script:lastExternalNrptMono = -10000.0

function Get-ExternalNrptNamespaces([switch]$Force) {
    $nowMono = Get-MonoSec
    if ((-not $Force) -and ($null -ne $script:cachedExternalNrptSet) -and (($nowMono - $script:lastExternalNrptMono) -lt 30.0)) {
        return $script:cachedExternalNrptSet
    }
    $set = @{}
    try {
        $rules = @(Get-DnsClientNrptRule -ErrorAction SilentlyContinue | Where-Object { [string]$_.Comment -ne "UnityMeshDiscord" })
        foreach ($r in $rules) {
            foreach ($nsRaw in @($r.Namespace)) {
                $nsClean = ([string]$nsRaw).Trim().TrimStart('.').ToLowerInvariant()
                if (-not [string]::IsNullOrWhiteSpace($nsClean)) {
                    $set[$nsClean] = $true
                }
            }
        }
    } catch {}
    $script:cachedExternalNrptSet = $set
    $script:lastExternalNrptMono = $nowMono
    return $script:cachedExternalNrptSet
}

function Get-ActiveTunPlan {
    $disc = Get-AppById "discord"
    $ser  = Get-AppById "serein"
    $spot = Get-AppById "spotify"
    $tg   = Get-AppById "telegram"
    $discordOn  = ($null -ne $disc -and [bool]$disc.enabled)
    $sereinOn   = ($null -ne $ser -and [bool]$ser.enabled)
    $spotifyOn  = ($null -ne $spot -and [bool]$spot.enabled)
    $telegramOn = ($null -ne $tg -and [bool]$tg.enabled)
    $discordSuiteOn = ($discordOn -or $sereinOn)

    $directSet = @{}
    foreach ($dd in @(Parse-DomainInput $script:state.custom_direct_domains)) {
        $directSet[$dd.ToLowerInvariant()] = $true
    }
    $extNrptSet = Get-ExternalNrptNamespaces

    $domains = @()
    $tunProcs = @()
    if ($discordSuiteOn) {
        foreach ($d in $script:discordDomains) {
            if ($domains -notcontains $d) { $domains += $d }
        }
        if ($discordOn) {
            foreach ($pName in @("Discord.exe", "discord.exe", "DiscordSystemHelper.exe", "DiscordPTB.exe", "DiscordCanary.exe")) {
                if ($tunProcs -notcontains $pName) { $tunProcs += $pName }
            }
        }
        if ($sereinOn) {
            foreach ($pName in @("serein.exe", "Serein.exe")) {
                if ($tunProcs -notcontains $pName) { $tunProcs += $pName }
            }
        }
    }
    if ($spotifyOn) {
        foreach ($d in $script:spotifyDomains) {
            if ($domains -notcontains $d) { $domains += $d }
        }
        foreach ($pName in @("Spotify.exe", "spotify.exe")) {
            if ($tunProcs -notcontains $pName) { $tunProcs += $pName }
        }
    }
    if ($telegramOn) {
        foreach ($d in $script:telegramDomains) {
            if ($domains -notcontains $d) { $domains += $d }
        }
        foreach ($pName in @("Telegram.exe", "telegram.exe", "AyuGram.exe", "ayugram.exe", "Kotatogram.exe", "Unigram.exe")) {
            if ($tunProcs -notcontains $pName) { $tunProcs += $pName }
        }
    }
    $customDomains = @()
    $extraCidrs = @()
    $anyDiscordVoice = $false
    $anyTelegramCidrs = $false
    foreach ($a in $script:state.apps) {
        if (-not $a.builtin -and [bool]$a.enabled) {
            $appDiscordVoice = $false
            $appTelegramCidrs = $false
            $preset = Resolve-CustomAppPreset ([string]$a.exe)
            if ($preset) {
                if ($preset.is_discord_fork) { $appDiscordVoice = $true; $anyDiscordVoice = $true }
                if ($preset.is_telegram_fork) { $appTelegramCidrs = $true; $anyTelegramCidrs = $true }
            }
            if ($a.mode -in @("discord_tun", "serein_tun")) {
                $appDiscordVoice = $true
                $anyDiscordVoice = $true
            }
            $appDoms = @(Parse-CleanDomains ([string]$a.domains))
            if (($appDoms.Count -eq 0) -and $appDiscordVoice) {
                $appDoms = @($script:discordDomains)
            } elseif ($appDoms.Count -eq 0 -and $preset -and $preset.domains) {
                $appDoms = @(Parse-CleanDomains ([string]$preset.domains))
            }
            $exeLeafLower = if (-not [string]::IsNullOrWhiteSpace([string]$a.exe)) { [System.IO.Path]::GetFileName(([string]$a.exe).Trim().Trim('"')).ToLowerInvariant() } else { "" }
            if ($exeLeafLower -eq "antigravity.exe") {
                foreach ($agProc in @("language_server.exe", "language_server_windows_x64.exe", "antigravity-tools.exe")) {
                    if ($tunProcs -notcontains $agProc) { $tunProcs += $agProc }
                }
                foreach ($agDom in @($script:antigravityCoreDomains)) {
                    $agLow = $agDom.ToLowerInvariant()
                    if (-not $directSet.ContainsKey($agLow) -and (-not $extNrptSet.ContainsKey($agLow))) {
                        if ($customDomains -notcontains $agDom) { $customDomains += $agDom }
                        if ($domains -notcontains $agDom) { $domains += $agDom }
                    }
                }
                foreach ($mcpDom in @(Get-AntigravityMcpDomains)) {
                    $mcpLow = $mcpDom.ToLowerInvariant()
                    if (-not $directSet.ContainsKey($mcpLow) -and (-not $extNrptSet.ContainsKey($mcpLow))) {
                        if ($customDomains -notcontains $mcpDom) { $customDomains += $mcpDom }
                        if ($domains -notcontains $mcpDom) { $domains += $mcpDom }
                    }
                }
            }
            if ($appDoms.Count -gt 0) {
                foreach ($d in $appDoms) {
                    $dLow = $d.ToLowerInvariant()
                    if ($directSet.ContainsKey($dLow) -or $extNrptSet.ContainsKey($dLow)) { continue }
                    if ($customDomains -notcontains $d) { $customDomains += $d }
                    if ($domains -notcontains $d) { $domains += $d }
                    if ($d -eq "discord.com") { $appDiscordVoice = $true; $anyDiscordVoice = $true }
                    if ($d -eq "telegram.org") { $appTelegramCidrs = $true; $anyTelegramCidrs = $true }
                }
            }
            $appHasExtraCidrs = $false
            if (-not [string]::IsNullOrWhiteSpace([string]$a.extra_cidrs)) {
                foreach ($tok in ([string]$a.extra_cidrs -split '[,;\s]+')) {
                    $c = $tok.Trim()
                    if ((Test-SafeExtraCidr $c)) {
                        $appHasExtraCidrs = $true
                        if ($extraCidrs -notcontains $c) { $extraCidrs += $c }
                    }
                }
            }
            if ($appDoms.Count -gt 0 -or $appHasExtraCidrs -or $appDiscordVoice -or $appTelegramCidrs -or ($a.mode -in @("proxy_env", "chromium", "discord_tun", "serein_tun"))) {
                $leaf = [System.IO.Path]::GetFileName([string]$a.exe)
                if (-not [string]::IsNullOrWhiteSpace($leaf)) {
                    if ($tunProcs -notcontains $leaf) { $tunProcs += $leaf }
                    $lowLeaf = $leaf.ToLowerInvariant()
                    if ($tunProcs -notcontains $lowLeaf) { $tunProcs += $lowLeaf }
                    if ($appDiscordVoice -and $lowLeaf.Contains("discord")) {
                        if ($tunProcs -notcontains "DiscordSystemHelper.exe") { $tunProcs += "DiscordSystemHelper.exe" }
                    }
                }
            }
        }
    }
    foreach ($cpd in @(Parse-DomainInput $script:state.custom_proxy_domains)) {
        $cpdLow = $cpd.ToLowerInvariant()
        if (-not $directSet.ContainsKey($cpdLow) -and (-not $extNrptSet.ContainsKey($cpdLow))) {
            if ($customDomains -notcontains $cpd) { $customDomains += $cpd }
            if ($domains -notcontains $cpd) { $domains += $cpd }
        }
    }
    foreach ($cdnDom in $script:robloxCdnDomains) {
        if ($domains -notcontains $cdnDom) { $domains += $cdnDom }
    }
    $fullVpnOn = [bool]$script:state.full_vpn
    return [ordered]@{
        discord_on            = $discordOn
        serein_on             = $sereinOn
        spotify_on            = $spotifyOn
        telegram_on           = $telegramOn
        full_vpn              = $fullVpnOn
        custom_discord_voice  = $anyDiscordVoice
        custom_telegram_cidrs = $anyTelegramCidrs
        custom_domains        = $customDomains
        cdn_proxy_domains     = @($script:robloxCdnDomains)
        extra_cidrs           = $extraCidrs
        domains               = $domains
        procs                 = $tunProcs
        need_singbox          = ($fullVpnOn -or $discordOn -or $sereinOn -or $telegramOn -or $anyDiscordVoice -or $anyTelegramCidrs -or ($customDomains.Count -gt 0) -or ($extraCidrs.Count -gt 0) -or ($script:robloxCdnDomains.Count -gt 0))
    }
}

$script:xrayProc       = $null
$script:sbProc         = $null
$script:vpnEnabled     = $false
$script:vpnStarting    = $false
$script:daemonShutdownRequested = $false
$script:controlListener = $null
$script:xrayMode       = "stopped"
$script:connectedAt    = $null
$script:vpnServerHost  = ""
$script:vpnServerPort  = 0
$script:lastXrayStartedAt    = [DateTime]::MinValue
$script:lastXrayStartedMono  = 0.0
$script:lastWakeAt           = [DateTime]::MinValue
$script:lastWakeMono         = -10000.0
$script:lastClockSyncAt      = [DateTime]::MinValue
$script:lastClockSyncMono    = -10000.0
$script:lastHasNet           = $false
$script:lastNetFingerprint   = ""
$script:healthProbeReq       = $null
$script:healthProbeIar       = $null
$script:healthProbeResp      = $null
$script:healthProbeStream    = $null
$script:healthProbeReadIar   = $null
$script:healthProbeBuf       = $null
$script:healthProbeBytes     = 0
$script:healthProbeIsPayload = $false
$script:lastHealthProbeFailedPayload = $false
$script:healthProbeCounter   = 0
$script:healthProbeStartedAt = [DateTime]::MinValue
$script:healthProbeStartedMono = 0.0
$script:probe36kPrimaryUrl   = "https://ajax.googleapis.com/ajax/libs/jquery/3.7.1/jquery.min.js"
$script:probe36kFallbackUrl  = "https://speed.cloudflare.com/__down?bytes=36864"
$script:probe36kMinBytes     = 32768
$script:domCaptureActive      = $false
$script:domCaptureStartedAt   = [DateTime]::MinValue
$script:domCaptureStartOffset = [int64]0
$script:lastAccessLogTrimAt   = [DateTime]::MinValue
$script:lastAccessLogTrimMono = 0.0
$script:healthFailCount       = 0
$script:failoverStreak        = 0
$script:healthProbeToggle     = $false
$script:lastHealthProbeAt     = [DateTime]::MinValue
$script:lastHealthProbeMono   = -10000.0
$script:healthIntervalSec     = 15
$script:healthRetryIntervalSec = 1
$script:healthProbeTimeoutMs  = 3500
$script:lastProbeRttMs        = -1
$script:lastLiveProbeRttMs    = -1
$script:highRttStreak         = 0
$script:lastDegradeSwitchAt   = [DateTime]::MinValue
$script:lastDegradeSwitchMono = -10000.0
$script:degradeRttThresholdMs     = 850
$script:degradePayloadThresholdMs = 2800
$script:degradeStreakRequired     = 3
$script:degradeCooldownSec        = 300
$script:lastLoopWallJumpSec       = 0.0
$script:socksDeadStreak       = 0
$script:profileFailStreak     = @{}
$script:profilePenaltyUntil   = @{}
$script:profilePenaltyUntilMono = @{}
$script:profileQuality        = @{}
$script:profileStableSince    = [DateTime]::MinValue
$script:profileStableSinceMono = -1.0
$script:cachedSpotifyIps      = @()
$script:sbFailStreak          = 0
$script:sbNextRetryMono       = 0.0
$script:lastTunCleanMono      = 0.0

function Mark-ProfileFailed([string]$profileId) {
    if ([string]::IsNullOrWhiteSpace($profileId)) { return }
    $cnt = 1
    if ($script:profileFailStreak.ContainsKey($profileId)) {
        $cnt = [int]$script:profileFailStreak[$profileId] + 1
    }
    $script:profileFailStreak[$profileId] = $cnt
    $penSec = if ($cnt -eq 1) { 90 } elseif ($cnt -eq 2) { 180 } else { 360 }
    $script:profilePenaltyUntil[$profileId] = (Get-Date).AddSeconds($penSec)
    $script:profilePenaltyUntilMono[$profileId] = (Get-MonoSec) + [double]$penSec
    $script:profileStableSince = [DateTime]::MinValue
    $script:profileStableSinceMono = -1.0
    Record-ProfileProbeResult $profileId $false -1
    Write-DaemonLog "Profile penalty ($profileId): fail#$cnt -> ${penSec}s cooldown"
}

function Test-ProfilePenalized([string]$profileId) {
    if ([string]::IsNullOrWhiteSpace($profileId)) { return $false }
    if ($script:profilePenaltyUntilMono.ContainsKey($profileId)) {
        if ((Get-MonoSec) -lt [double]$script:profilePenaltyUntilMono[$profileId]) {
            return $true
        }
    }
    return $false
}

function Clear-ProfilePenalty([string]$profileId) {
    if ([string]::IsNullOrWhiteSpace($profileId)) { return }
    if ($script:profilePenaltyUntil.ContainsKey($profileId)) { $script:profilePenaltyUntil.Remove($profileId) }
    if ($script:profilePenaltyUntilMono.ContainsKey($profileId)) { $script:profilePenaltyUntilMono.Remove($profileId) }
    if ($script:profileFailStreak.ContainsKey($profileId)) { $script:profileFailStreak.Remove($profileId) }
}

function Clear-AllProfilePenalties {
    $script:profileFailStreak.Clear()
    $script:profilePenaltyUntil.Clear()
    $script:profilePenaltyUntilMono.Clear()
    $script:profileStableSince = [DateTime]::MinValue
    $script:profileStableSinceMono = -1.0
}

function Record-ProfileProbeResult([string]$profileId, [bool]$ok, [int]$rttMs, [string]$kind = "race", [int]$payloadMs = -1) {
    if ([string]::IsNullOrWhiteSpace($profileId)) { return }
    if ($null -eq $script:profileQuality) { $script:profileQuality = @{} }
    if (-not $script:profileQuality.ContainsKey($profileId)) {
        $script:profileQuality[$profileId] = @{
            ema_rtt          = 0.0
            race_rtt_ema     = 0.0
            race_payload_ema = 0.0
            health_rtt_ema   = 0.0
            ok_streak        = 0
            fail_count       = 0
            last_ok_at       = [DateTime]::MinValue
        }
    }
    $q = $script:profileQuality[$profileId]
    if ($ok) {
        $q.ok_streak = [int]$q.ok_streak + 1
        $q.last_ok_at = Get-Date
        if ($kind -eq "health") {
            if ($rttMs -gt 0) {
                if ([double]$q.health_rtt_ema -le 0.0) {
                    $q.health_rtt_ema = [double]$rttMs
                } else {
                    $q.health_rtt_ema = (0.35 * [double]$rttMs) + (0.65 * [double]$q.health_rtt_ema)
                }
            }
        } else {
            if ($rttMs -gt 0) {
                if ([double]$q.race_rtt_ema -le 0.0) {
                    $q.race_rtt_ema = [double]$rttMs
                } else {
                    $q.race_rtt_ema = (0.35 * [double]$rttMs) + (0.65 * [double]$q.race_rtt_ema)
                }
                $q.ema_rtt = [double]$q.race_rtt_ema
            }
            if ($payloadMs -gt 0) {
                if ([double]$q.race_payload_ema -le 0.0) {
                    $q.race_payload_ema = [double]$payloadMs
                } else {
                    $q.race_payload_ema = (0.35 * [double]$payloadMs) + (0.65 * [double]$q.race_payload_ema)
                }
            }
        }
    } else {
        $q.ok_streak = 0
        $q.fail_count = [int]$q.fail_count + 1
    }
}

function Test-IsBridgeNode($prof) {
    if ($null -eq $prof) { return $false }
    $txt = ([string]$prof.label) + " " + ([string]$prof.name)
    return ($txt -match '(?i)(мост|bridge|relay|транзит|transit)')
}

function Get-SmartProfileScore($prof, [int]$rttMs, [int]$payloadMs = 0) {
    if ($null -eq $prof) { return 999999 }
    $measured = [double][Math]::Max(1, $rttMs)
    if ($payloadMs -gt 0) {
        $measured += (0.35 * [double]$payloadMs)
    }
    $base = $measured
    $q = $null
    if ($null -ne $script:profileQuality -and $script:profileQuality.ContainsKey($prof.id)) {
        $q = $script:profileQuality[$prof.id]
        if ([double]$q.race_rtt_ema -gt 0.0) {
            $hist = [double]$q.race_rtt_ema
            if ([double]$q.race_payload_ema -gt 0.0) {
                $hist += (0.35 * [double]$q.race_payload_ema)
            }
            $base = (0.75 * $measured) + (0.25 * $hist)
        }
    }
    $score = $base
    if ($prof.is_sub -eq $true) {
        $uriStr = [string]$prof.uri
        if ($prof.network -eq "hy2_udp" -or $prof.scheme -eq "trojan" -or $uriStr -match '(?i)type=(xhttp|splithttp)') {
            $score -= 15.0
        }
        if ($prof.scheme -eq "vless" -and $uriStr -match '(?i)flow=xtls-rprx-vision') {
            $score += 30.0
        }
        if (Test-IsBridgeNode $prof) {
            $score += 40.0
        }
    } else {
        $tier = Get-ProfileTier $prof
        if ($tier -eq 2) { $score += 45.0 }
        elseif ($tier -eq 3) { $score += 140.0 }
        elseif ($tier -ge 4) { $score += 240.0 }
    }
    if ($null -ne $script:profileFailStreak -and $script:profileFailStreak.ContainsKey($prof.id)) {
        $score += (150.0 * [int]$script:profileFailStreak[$prof.id])
    }
    if ($null -ne $q -and [int]$q.ok_streak -ge 3) {
        $score -= 20.0
    }
    return [int][Math]::Max(1, [Math]::Round($score))
}

$script:geodataLastCheckPath  = "$base\geodata-lastcheck.txt"
$script:geodataLastResultPath = "$logDir\geodata-last-result.txt"
$script:geodataReadyDir       = "$logDir\geodata-ready"
$script:geodataWorkerScript   = "$logDir\geodata-worker.ps1"
$script:geodataWorkerProc     = $null
$script:geodataIntervalDays   = 7
$script:geodataManualPending  = $false

$script:cacheLastAt    = [DateTime]::MinValue
$script:cacheLastMono  = -10000.0
$script:cachedTunUp    = $false
$script:cachedTunMet   = 0
$script:cachedDefIface = ""
$script:cachedNrpt     = $false
$script:cachedLocalDns = "1.1.1.1"
$script:activeSingBoxLocalDns = ""

function Refresh-NetCache([switch]$Force) {
    if (-not $Force) {
        if (((Get-MonoSec) - $script:cacheLastMono) -lt 15.0) {
            return
        }
        try {
            $tunUp = $false
            foreach ($nic in [System.Net.NetworkInformation.NetworkInterface]::GetAllNetworkInterfaces()) {
                if ($nic.OperationalStatus -eq [System.Net.NetworkInformation.OperationalStatus]::Up -and $nic.Name -eq "unitymesh-discord") {
                    $tunUp = $true
                    break
                }
            }
            $script:cachedTunUp = $tunUp
            if (-not $tunUp) { $script:cachedTunMet = 0 }

            $fpFast = Get-NetFingerprint
            if ($fpFast.has_net) {
                if ($fpFast.iface_name) { $script:cachedDefIface = $fpFast.iface_name }
                if ($fpFast.dns -and ($fpFast.dns -match '^\d{1,3}(\.\d{1,3}){3}$')) {
                    $script:cachedLocalDns = $fpFast.dns
                }
            }
        } catch {}
        $script:cacheLastAt = Get-Date
        $script:cacheLastMono = Get-MonoSec
        return
    }

    $tunIf = Get-NetIPInterface -InterfaceAlias "unitymesh-discord" -AddressFamily IPv4 -ErrorAction SilentlyContinue
    $script:cachedTunUp  = ($null -ne $tunIf)
    $script:cachedTunMet = if ($script:cachedTunUp) { [int]$tunIf.InterfaceMetric } else { 0 }

    $allDefRoutes = @(Get-NetRoute -DestinationPrefix "0.0.0.0/0" -AddressFamily IPv4 -ErrorAction SilentlyContinue |
        Sort-Object { [int]$_.RouteMetric + [int]$_.InterfaceMetric })
    $defRoute = $allDefRoutes | Select-Object -First 1
    $script:cachedDefIface = if ($defRoute) { [string]$defRoute.InterfaceAlias } else { "" }

    $physRoute = $allDefRoutes | Where-Object { $_.InterfaceAlias -notmatch '(?i)(unitymesh|wintun|wireguard|happ|tap|loopback|vethernet)' } | Select-Object -First 1
    if ($null -eq $physRoute) { $physRoute = $defRoute }
    if ($physRoute) {
        $dnsObj = Get-DnsClientServerAddress -InterfaceIndex $physRoute.InterfaceIndex -AddressFamily IPv4 -ErrorAction SilentlyContinue
        $cand = $null
        if ($dnsObj -and $dnsObj.ServerAddresses -and $dnsObj.ServerAddresses.Count -gt 0) {
            $cand = $dnsObj.ServerAddresses | Where-Object { $_ -notmatch '^(127\.|172\.20\.0\.)' } | Select-Object -First 1
        }
        if ($cand -and ($cand -notmatch '^(127\.|172\.20\.0\.)')) {
            $script:cachedLocalDns = $cand
        } elseif ($physRoute.NextHop -and $physRoute.NextHop -ne "0.0.0.0" -and ($physRoute.NextHop -notmatch '^(127\.|172\.20\.0\.)')) {
            $script:cachedLocalDns = $physRoute.NextHop
        }
    }
    if (-not $script:cachedLocalDns -or ($script:cachedLocalDns -match '^(127\.|172\.20\.0\.)')) {
        $fpFallback = Get-NetFingerprint
        if ($fpFallback.has_net -and $fpFallback.dns -and ($fpFallback.dns -notmatch '^(127\.|172\.20\.0\.)')) {
            $script:cachedLocalDns = $fpFallback.dns
        }
    }

    $nrptRule = Get-DnsClientNrptRule -ErrorAction SilentlyContinue | Where-Object { $_.Comment -eq "UnityMeshDiscord" } | Select-Object -First 1
    $script:cachedNrpt = ($null -ne $nrptRule)
    $script:cacheLastAt = Get-Date
    $script:cacheLastMono = Get-MonoSec
}

function Get-NetFingerprint {
    try {
        $routeMetricByIdx = @{}
        try {
            $defRoutes = @(Get-NetRoute -DestinationPrefix "0.0.0.0/0" -AddressFamily IPv4 -ErrorAction SilentlyContinue)
            foreach ($rt in $defRoutes) {
                $rIdx = [int]$rt.InterfaceIndex
                $rMet = [int]$rt.RouteMetric + [int]$rt.InterfaceMetric
                if (-not $routeMetricByIdx.ContainsKey($rIdx) -or $rMet -lt [int]$routeMetricByIdx[$rIdx]) {
                    $routeMetricByIdx[$rIdx] = $rMet
                }
            }
        } catch {}

        $nics = [System.Net.NetworkInformation.NetworkInterface]::GetAllNetworkInterfaces()
        $candidates = New-Object System.Collections.Generic.List[object]
        foreach ($nic in $nics) {
            if ($nic.OperationalStatus -ne [System.Net.NetworkInformation.OperationalStatus]::Up) { continue }
            if ($nic.NetworkInterfaceType -eq [System.Net.NetworkInformation.NetworkInterfaceType]::Loopback -or
                $nic.NetworkInterfaceType -eq [System.Net.NetworkInformation.NetworkInterfaceType]::Tunnel) { continue }
            $meta = ($nic.Name + " " + $nic.Description)
            if ($meta -match '(?i)(unitymesh|wintun|wireguard|happ|tap|loopback|vethernet)') { continue }

            $props = $nic.GetIPProperties()
            if ($null -eq $props) { continue }

            $gw = ""
            foreach ($g in $props.GatewayAddresses) {
                if ($g.Address -and $g.Address.AddressFamily -eq [System.Net.Sockets.AddressFamily]::InterNetwork) {
                    $gs = $g.Address.ToString()
                    if ($gs -and $gs -ne "0.0.0.0") { $gw = $gs; break }
                }
            }
            if ([string]::IsNullOrEmpty($gw)) { continue }

            $ip = ""
            foreach ($u in $props.UnicastAddresses) {
                if ($u.Address -and $u.Address.AddressFamily -eq [System.Net.Sockets.AddressFamily]::InterNetwork) {
                    $us = $u.Address.ToString()
                    if ($us -and $us -notmatch '^169\.254\.') { $ip = $us; break }
                }
            }

            $dns = ""
            foreach ($d in $props.DnsAddresses) {
                if ($d -and $d.AddressFamily -eq [System.Net.Sockets.AddressFamily]::InterNetwork) {
                    $ds = $d.ToString()
                    if ($ds -and $ds -notmatch '^(127\.|172\.20\.0\.)') { $dns = $ds; break }
                }
            }
            if ([string]::IsNullOrEmpty($dns)) { $dns = $gw }

            $prio = 100000
            try {
                $v4p = $props.GetIPv4Properties()
                if ($null -ne $v4p) {
                    $ifIdx = [int]$v4p.Index
                    if ($routeMetricByIdx.ContainsKey($ifIdx)) {
                        $prio = [int]$routeMetricByIdx[$ifIdx]
                    } else {
                        $prio = 50000 + $ifIdx
                    }
                }
            } catch {}

            $candidates.Add([ordered]@{
                prio        = $prio
                has_net     = $true
                fingerprint = "$($nic.Id)|$ip|$gw|$dns"
                dns         = $dns
                gateway     = $gw
                iface_name  = [string]$nic.Name
            })
        }
        if ($candidates.Count -gt 0) {
            return ($candidates | Sort-Object { $_.prio } | Select-Object -First 1)
        }
    } catch {}
    return [ordered]@{
        has_net     = $false
        fingerprint = ""
        dns         = ""
        gateway     = ""
        iface_name  = ""
    }
}

function Get-CurrentNetworkKey {
    $fp = Get-NetFingerprint
    if (-not $fp.has_net) { return "" }
    $ssid = ""
    try {
        $wlanLines = & netsh wlan show interfaces 2>$null
        foreach ($line in $wlanLines) {
            if ($line -match '^\s*SSID\s*:\s*(.+)$' -and $line -notmatch '^\s*BSSID\s*:') {
                $ssid = $Matches[1].Trim()
                break
            }
        }
    } catch {}
    $raw = "$ssid|$($fp.iface_name)|$($fp.gateway)|$($fp.dns)"
    $sha = $null
    try {
        $sha = [System.Security.Cryptography.SHA256]::Create()
        $bytes = $utf8NoBom.GetBytes($raw)
        $hash = $sha.ComputeHash($bytes)
        $sb = New-Object System.Text.StringBuilder
        for ($i = 0; $i -lt 6; $i++) {
            [void]$sb.AppendFormat("{0:x2}", $hash[$i])
        }
        return "net_" + $sb.ToString()
    } catch {
        return ""
    } finally {
        if ($null -ne $sha) { try { $sha.Dispose() } catch {} }
    }
}

function Remember-NetworkProfile([string]$profileId) {
    if ([string]::IsNullOrWhiteSpace($profileId)) { return }
    if ($null -eq (Get-ProfileById $profileId)) { return }
    $netKey = Get-CurrentNetworkKey
    if ([string]::IsNullOrWhiteSpace($netKey)) { return }

    $alreadySame = ($null -ne $script:state.network_profiles -and $script:state.network_profiles.Contains($netKey) -and [string]$script:state.network_profiles[$netKey] -eq $profileId)
    $updated = [ordered]@{}
    if ($null -ne $script:state.network_profiles) {
        foreach ($k in $script:state.network_profiles.Keys) {
            if ([string]$k -ne $netKey) {
                $updated[[string]$k] = [string]$script:state.network_profiles[$k]
            }
        }
    }
    $updated[$netKey] = $profileId
    while ($updated.Count -gt 20) {
        $firstKey = $null
        foreach ($k in $updated.Keys) { $firstKey = $k; break }
        if ($null -eq $firstKey) { break }
        $updated.Remove($firstKey)
    }
    $script:state.network_profiles = $updated
    Save-State
    if (-not $alreadySame) {
        Write-DaemonLog "Remembered profile $profileId for network $netKey"
    }
}

function Build-XrayInboundsInfo {
    $inbounds = @()
    # Internal dedicated inbounds (always follow global VPN state)
    $inbounds += '{"tag":"in-singbox","listen":"127.0.0.1","port":20812,"protocol":"socks","settings":{"auth":"noauth","udp":true,"ip":"127.0.0.1"},"sniffing":{"enabled":true,"destOverride":["http","tls","quic"],"routeOnly":true}}'
    $inbounds += '{"tag":"in-diag-http","listen":"127.0.0.1","port":10894,"protocol":"http"}'

    $seenPorts = @{ 20812 = $true; 10894 = $true; 10819 = $true }
    $proxyTags = @("in-singbox", "in-diag-http")
    $directTags = @()

    $has10808 = $false
    foreach ($a in $script:state.apps) {
        if ([int]$a.port -eq 10808) { $has10808 = $true }
    }
    if (-not $has10808) {
        $seenPorts[20808] = $true
        $inbounds += '{"tag":"in-socks-default","listen":"127.0.0.1","port":20808,"protocol":"socks","settings":{"auth":"noauth","udp":true,"ip":"127.0.0.1"},"sniffing":{"enabled":true,"destOverride":["http","tls","quic"],"routeOnly":true}}'
        $proxyTags += "in-socks-default"
    }

    foreach ($a in $script:state.apps) {
        if ([int]$a.port -le 0) { continue }
        $sPort = [int]$a.port + 10000
        if (-not $seenPorts.ContainsKey($sPort)) {
            $seenPorts[$sPort] = $true
            $tagSocks = "in-" + $a.id
            $inbounds += ('{{"tag":"{0}","listen":"127.0.0.1","port":{1},"protocol":"socks","settings":{{"auth":"noauth","udp":true,"ip":"127.0.0.1"}},"sniffing":{{"enabled":true,"destOverride":["http","tls","quic"],"routeOnly":true}}}}' -f (Escape-JsonAscii $tagSocks), $sPort)
            if ([bool]$a.enabled -or ([int]$a.port -eq 10808)) { $proxyTags += $tagSocks } else { $directTags += $tagSocks }
        }

        if ([int]$a.http_port -gt 0) {
            $hPort = [int]$a.http_port + 10000
            if (-not $seenPorts.ContainsKey($hPort)) {
                $seenPorts[$hPort] = $true
                $tagHttp = "in-" + $a.id + "-http"
                $inbounds += ('{{"tag":"{0}","listen":"127.0.0.1","port":{1},"protocol":"http","sniffing":{{"enabled":true,"destOverride":["http","tls","quic"],"routeOnly":true}}}}' -f (Escape-JsonAscii $tagHttp), $hPort)
                if ([bool]$a.enabled) { $proxyTags += $tagHttp } else { $directTags += $tagHttp }
            }
        }
    }

    return [ordered]@{
        inbounds   = $inbounds
        proxyTags  = $proxyTags
        directTags = $directTags
    }
}

function Build-XrayRoutingRules([string[]]$proxyTags, [string[]]$directTags, [bool]$includeApiRule) {
    $rules = @()
    if ($includeApiRule) {
        $rules += '{"ruleTag":"api-rule","type":"field","inboundTag":["api-in"],"outboundTag":"api"}'
    }
    $rules += '{"type":"field","ip":["127.0.0.0/8","10.0.0.0/8","172.16.0.0/12","192.168.0.0/16","169.254.0.0/16","100.64.0.0/10","::1/128","fe80::/10","fc00::/7"],"outboundTag":"direct"}'
    if ($directTags.Count -gt 0) {
        $rules += ('{{"type":"field","inboundTag":{0},"outboundTag":"direct"}}' -f (Format-JsonStringArray $directTags))
    }
    if ($script:state.custom_direct_domains -and $script:state.custom_direct_domains.Count -gt 0) {
        $custDirect = @()
        foreach ($cd in $script:state.custom_direct_domains) {
            if (-not [string]::IsNullOrWhiteSpace($cd)) { $custDirect += ("domain:" + $cd) }
        }
        if ($custDirect.Count -gt 0) {
            $rules += ('{{"type":"field","domain":{0},"outboundTag":"direct"}}' -f (Format-JsonStringArray $custDirect))
        }
    }
    if ($script:state.custom_proxy_domains -and $script:state.custom_proxy_domains.Count -gt 0 -and $proxyTags.Count -gt 0) {
        $custProxy = @()
        foreach ($cp in $script:state.custom_proxy_domains) {
            if (-not [string]::IsNullOrWhiteSpace($cp)) { $custProxy += ("domain:" + $cp) }
        }
        if ($custProxy.Count -gt 0) {
            $rules += ('{{"type":"field","inboundTag":{0},"domain":{1},"outboundTag":"proxy"}}' -f (Format-JsonStringArray $proxyTags), (Format-JsonStringArray $custProxy))
        }
    }
    if (-not [bool]$script:state.full_vpn) {
        $rules += '{"type":"field","ip":["128.116.0.0/17"],"outboundTag":"direct"}'
        $rules += '{"type":"field","domain":["domain:roblox.com","domain:robloxlabs.com","domain:rblx.co"],"outboundTag":"direct"}'
    }
    if ([bool]$script:state.bypass_ru) {
        $ruDomains = @(
            "domain:ru", "domain:su", "domain:xn--p1ai", "domain:moscow", "domain:xn--80adxhks",
            "domain:xn--p1acf", "domain:tatar", "domain:xn--d1acj3b",
            "domain:ozonusercontent.com", "domain:ozon.st", "domain:ozon.travel", "domain:ozon.tech", "domain:ozon.com",
            "domain:wbbasket.ru", "domain:wbstatic.net",
            "domain:vk.com", "domain:vk.me", "domain:userapi.com", "domain:vkuservideo.net", "domain:vkuseraudio.net",
            "domain:vk-cdn.net", "domain:vk-portal.net", "domain:mycdn.me",
            "domain:yandex.com", "domain:yandex.net", "domain:yastatic.net",
            "domain:avito.st",
            "domain:sberbank.com", "domain:tinkoff.com", "domain:alfabank.com",
            "domain:2gis.com", "domain:2gis.biz", "domain:ok.me", "domain:habr.com",
            "domain:ivi.tv", "domain:premier.one", "domain:smailru.net", "domain:pobeda.aero",
            "domain:lenta.com", "domain:moex.com", "domain:stepik.org",
            "domain:megafon.com", "domain:mts.com", "domain:beeline.com"
        )
        if (Test-Path (Join-Path $binDir "geosite.dat")) {
            $ruDomains += "geosite:category-ru"
            $ruDomains += "geosite:category-gov-ru"
        }
        $rules += ('{{"type":"field","domain":{0},"outboundTag":"direct"}}' -f (Format-JsonStringArray $ruDomains))
        if (Test-Path (Join-Path $binDir "geoip.dat")) {
            $rules += '{"type":"field","ip":["geoip:ru"],"outboundTag":"direct"}'
        }
    }
    if ($proxyTags.Count -gt 0) {
        $rules += ('{{"type":"field","inboundTag":{0},"outboundTag":"proxy"}}' -f (Format-JsonStringArray $proxyTags))
    }
    return '{{"domainStrategy":"AsIs","rules":[{0}]}}' -f ($rules -join ",")
}

function Test-IsPrivateHostAddress([string]$addr) {
    if ([string]::IsNullOrWhiteSpace($addr)) { return $false }
    $clean = $addr.Trim().Trim('[', ']')
    [System.Net.IPAddress]$ip = $null
    if (-not [System.Net.IPAddress]::TryParse($clean, [ref]$ip)) { return $false }
    if ($ip.IsIPv4MappedToIPv6) { $ip = $ip.MapToIPv4() }
    if ([System.Net.IPAddress]::IsLoopback($ip)) { return $true }
    $b = $ip.GetAddressBytes()
    if ($ip.AddressFamily -eq [System.Net.Sockets.AddressFamily]::InterNetwork -and $b.Length -eq 4) {
        if ($b[0] -eq 10) { return $true }
        if ($b[0] -eq 172 -and $b[1] -ge 16 -and $b[1] -le 31) { return $true }
        if ($b[0] -eq 192 -and $b[1] -eq 168) { return $true }
        if ($b[0] -eq 169 -and $b[1] -eq 254) { return $true }
        return $false
    }
    if ($ip.AddressFamily -eq [System.Net.Sockets.AddressFamily]::InterNetworkV6 -and $b.Length -eq 16) {
        if (($b[0] -band 0xFE) -eq 0xFC) { return $true }
        if ($b[0] -eq 0xFE -and ($b[1] -band 0xC0) -eq 0x80) { return $true }
    }
    return $false
}

function Test-IsValidBase64Bytes([string]$val, [int]$expectedLen, [switch]$RawUrl) {
    if ([string]::IsNullOrWhiteSpace($val)) { return $false }
    $s = $val.Trim()
    if ($RawUrl) {
        if ($s -notmatch '^[A-Za-z0-9_-]+$') { return $false }
        $s = $s.Replace('-', '+').Replace('_', '/')
        while (($s.Length % 4) -ne 0) { $s += "=" }
    } else {
        if ($s -notmatch '^[A-Za-z0-9+/=]+$' -or (($s.Length % 4) -ne 0)) { return $false }
    }
    try {
        $rawBytes = [Convert]::FromBase64String($s)
        return ($null -ne $rawBytes -and $rawBytes.Length -eq $expectedLen)
    } catch {
        return $false
    }
}

function Build-SubXrayStreamSettings($qMap, [string]$defaultHost, [string]$scheme) {
    $net = if ($qMap["type"]) { $qMap["type"].Trim().ToLowerInvariant() } else { "tcp" }
    if ($net -eq "raw") { $net = "tcp" }
    if ($net -notin @("tcp", "ws", "grpc", "xhttp", "splithttp", "httpupgrade", "kcp")) { return $null }
    $sec = if ($qMap["security"]) { $qMap["security"].Trim().ToLowerInvariant() } else { "none" }
    if ($scheme -eq "trojan" -and $sec -eq "none" -and $qMap["security"] -ne "none") { $sec = "tls" }

    $validFps = @("chrome", "firefox", "safari", "ios", "android", "edge", "360", "qq", "random", "randomized", "")
    $fpRaw = if ($qMap["fp"]) { ([string]$qMap["fp"]).Trim().ToLowerInvariant() } else { "chrome" }
    $fpVal = if ($validFps -contains $fpRaw) { $(if ($fpRaw -eq "") { "chrome" } else { $fpRaw }) } else { "chrome" }

    $ss = [ordered]@{ network = $net }
    if ($net -eq "ws") {
        $wsSet = [ordered]@{ path = $(if ($qMap["path"]) { $qMap["path"] } else { "/" }) }
        if ($qMap["host"]) { $wsSet.host = $qMap["host"] }
        $ss.wsSettings = $wsSet
    } elseif ($net -eq "grpc") {
        $grpcSet = [ordered]@{ serviceName = $(if ($qMap["servicename"]) { $qMap["servicename"] } else { "" }) }
        if ($qMap["mode"] -eq "multi") { $grpcSet.multiMode = $true }
        $ss.grpcSettings = $grpcSet
    } elseif ($net -eq "xhttp" -or $net -eq "splithttp") {
        $ss.network = "xhttp"
        $xModeRaw = if ($qMap["mode"]) { ([string]$qMap["mode"]).Trim().ToLowerInvariant() } else { "auto" }
        $xMode = if ($xModeRaw -in @("auto", "packet-up", "stream-up", "stream-one")) { $xModeRaw } else { "auto" }
        $xhSet = [ordered]@{
            path = $(if ($qMap["path"]) { $qMap["path"] } else { "/" })
            mode = $xMode
        }
        if ($qMap["host"]) { $xhSet.host = $qMap["host"] }
        $ss.xhttpSettings = $xhSet
    } elseif ($net -eq "httpupgrade") {
        $huSet = [ordered]@{ path = $(if ($qMap["path"]) { $qMap["path"] } else { "/" }) }
        if ($qMap["host"]) { $huSet.host = $qMap["host"] }
        $ss.httpupgradeSettings = $huSet
    }

    if ($sec -eq "reality") {
        $pbkVal = if ($qMap["pbk"]) { ([string]$qMap["pbk"]).Trim().TrimEnd('=') } else { "" }
        if ($pbkVal.Length -ne 43 -or (-not (Test-IsValidBase64Bytes $pbkVal 32 -RawUrl))) { return $null }
        $sidVal = if ($qMap["sid"]) { ([string]$qMap["sid"]).Trim() } else { "" }
        if ($sidVal -ne "" -and ($sidVal -notmatch '^([0-9a-fA-F]{2}){1,8}$')) { return $null }
        $spxVal = if ($qMap["spx"]) { [string]$qMap["spx"] } else { "/" }
        if ($spxVal -match '%(?![0-9A-Fa-f]{2})') { $spxVal = "/" }
        $ss.security = "reality"
        $ss.realitySettings = [ordered]@{
            fingerprint = $fpVal
            serverName  = $(if ($qMap["sni"]) { $qMap["sni"] } else { $defaultHost })
            publicKey   = $pbkVal
            shortId     = $sidVal
            spiderX     = $spxVal
        }
    } elseif ($sec -eq "tls") {
        $ss.security = "tls"
        $tlsSet = [ordered]@{
            serverName  = $(if ($qMap["sni"]) { $qMap["sni"] } elseif ($qMap["host"]) { $qMap["host"] } else { $defaultHost })
            fingerprint = $fpVal
        }
        if ($qMap["alpn"]) {
            $alpnArr = @($qMap["alpn"] -split ',' | ForEach-Object { $_.Trim() } | Where-Object { $_ -ne "" })
            if ($alpnArr.Count -gt 0) { $tlsSet.alpn = $alpnArr }
        }
        if ($qMap["allowinsecure"] -eq "1" -or $qMap["allowinsecure"] -eq "true" -or $qMap["insecure"] -eq "1" -or $qMap["insecure"] -eq "true") {
            $tlsSet.allowInsecure = $true
        }
        $ss.tlsSettings = $tlsSet
    }

    $ss.sockopt = [ordered]@{ tcpKeepAliveIdle = 15; tcpKeepAliveInterval = 5; tcpNoDelay = $true }
    return $ss
}

function Build-SubXrayOutboundObject($prof, [string]$tag = "proxy") {
    if ($null -eq $prof -or $prof.is_sub -ne $true -or $prof.network -eq "hy2_udp") {
        return $null
    }
    $parsedNode = Parse-SubscriptionUri ([string]$prof.uri) ([string]$prof.sub_id) 0
    if ($null -eq $parsedNode) { return $null }
    $pHost = [string]$prof.host
    $pPort = [int]$prof.port
    $ob = $null
    if ($prof.scheme -eq "vless") {
        $qMap = $parsedNode.info.query
        $vlessId = ([string]$parsedNode.info.user).Trim()
        if ([string]::IsNullOrWhiteSpace($vlessId)) { return $null }
        $ssObj = Build-SubXrayStreamSettings $qMap $pHost "vless"
        if ($null -eq $ssObj) { return $null }
        $encStr = if ($qMap["encryption"]) { ([string]$qMap["encryption"]).Trim() } else { "none" }
        $encLow = $encStr.ToLowerInvariant()
        if ($encLow -ne "none" -and ($encLow -notmatch '^mlkem768x25519plus\.')) { return $null }
        $secKind = if ($ssObj.Contains("security")) { [string]$ssObj.security } else { "none" }
        if ($secKind -eq "none" -and $encLow -eq "none" -and (-not (Test-IsPrivateHostAddress $pHost))) {
            return $null
        }
        $userObj = [ordered]@{ id = $vlessId; encryption = $encStr }
        $flowVal = if ($qMap["flow"]) { ([string]$qMap["flow"]).Trim() } else { "" }
        if (-not [string]::IsNullOrWhiteSpace($flowVal) -and $flowVal.ToLowerInvariant() -in @("xtls-rprx-vision", "xtls-rprx-vision-udp443")) {
            if (($ssObj.network -eq "tcp") -and ($secKind -in @("tls", "reality"))) {
                $userObj.flow = $flowVal
            }
        }
        $ob = [ordered]@{
            tag            = $tag
            protocol       = "vless"
            settings       = [ordered]@{ vnext = @( [ordered]@{ address = $pHost; port = $pPort; users = @( $userObj ) } ) }
            streamSettings = $ssObj
        }
    } elseif ($prof.scheme -eq "trojan") {
        $qMap = $parsedNode.info.query
        $trPass = [string]$parsedNode.info.user
        if ([string]::IsNullOrWhiteSpace($trPass)) { return $null }
        $ssObj = Build-SubXrayStreamSettings $qMap $pHost "trojan"
        if ($null -eq $ssObj) { return $null }
        $secKind = if ($ssObj.Contains("security")) { [string]$ssObj.security } else { "none" }
        if ($secKind -eq "none" -and (-not (Test-IsPrivateHostAddress $pHost))) {
            return $null
        }
        $ob = [ordered]@{
            tag            = $tag
            protocol       = "trojan"
            settings       = [ordered]@{ servers = @( [ordered]@{ address = $pHost; port = $pPort; password = $trPass } ) }
            streamSettings = $ssObj
        }
    } elseif ($prof.scheme -eq "vmess") {
        $vm = $parsedNode.info
        if ($vm.ContainsKey("uuid")) {
            $qMap = @{ type = $vm.type; security = $vm.security; path = $vm.path; host = $vm.host; sni = $vm.sni; fp = $vm.fp; alpn = $vm.alpn; servicename = $vm.servicename; mode = $vm.mode; allowinsecure = $vm.allowinsecure }
            $vmId = ([string]$vm.uuid).Trim()
            $vmAid = [int]$vm.aid
            $vmScy = if ($vm.scy) { [string]$vm.scy } else { "auto" }
        } else {
            $qMap = $vm.query
            $vmId = ([string]$vm.user).Trim()
            $vmAid = if ($qMap -and $qMap["aid"]) { [int]$qMap["aid"] } else { 0 }
            $vmScy = if ($qMap -and $qMap["scy"]) { [string]$qMap["scy"] } else { "auto" }
        }
        [Guid]$parsedGuid = [Guid]::Empty
        if ([string]::IsNullOrWhiteSpace($vmId) -or (-not [Guid]::TryParse($vmId, [ref]$parsedGuid))) { return $null }
        $ssObj = Build-SubXrayStreamSettings $qMap $pHost "vmess"
        if ($null -eq $ssObj) { return $null }
        $ob = [ordered]@{
            tag            = $tag
            protocol       = "vmess"
            settings       = [ordered]@{ vnext = @( [ordered]@{ address = $pHost; port = $pPort; users = @( [ordered]@{ id = $vmId; alterId = $vmAid; security = $vmScy } ) } ) }
            streamSettings = $ssObj
        }
    } elseif ($prof.scheme -eq "ss") {
        $uParts = ([string]$parsedNode.info.user) -split ':', 2
        if ($uParts.Count -lt 2) { return $null }
        $ssMethod = ([string]$uParts[0]).Trim().ToLowerInvariant()
        $ssPass = [string]$uParts[1]
        $validSsMethods = @(
            "2022-blake3-aes-128-gcm", "2022-blake3-aes-256-gcm", "2022-blake3-chacha20-poly1305",
            "aes-256-gcm", "aes-128-gcm", "chacha20-poly1305", "chacha20-ietf-poly1305",
            "xchacha20-poly1305", "xchacha20-ietf-poly1305"
        )
        if ([string]::IsNullOrWhiteSpace($ssPass) -or ($validSsMethods -notcontains $ssMethod)) { return $null }
        if ($ssMethod.StartsWith("2022-blake3-")) {
            $reqKeyLen = if ($ssMethod -eq "2022-blake3-aes-128-gcm") { 16 } else { 32 }
            $pskParts = @($ssPass -split ':')
            if ($pskParts.Count -eq 0) { return $null }
            foreach ($pk in $pskParts) {
                if (-not (Test-IsValidBase64Bytes $pk $reqKeyLen)) { return $null }
            }
        }
        $ob = [ordered]@{
            tag      = $tag
            protocol = "shadowsocks"
            settings = [ordered]@{ servers = @( [ordered]@{ address = $pHost; port = $pPort; method = $ssMethod; password = $ssPass } ) }
        }
    }
    return $ob
}

function Build-XrayOutboundsForProfile($prof) {
    if ($null -eq $prof -or $prof.is_sub -ne $true) {
        throw "no_subscription_profile"
    }
    if ($prof.network -eq "hy2_udp") {
        return [ordered]@{
            prof          = $prof
            host          = [string]$prof.host
            port          = [int]$prof.port
            outboundsJson = '[{"tag":"proxy","protocol":"socks","settings":{"servers":[{"address":"127.0.0.1","port":10895}]}},{"tag":"direct","protocol":"freedom"}]'
        }
    }
    $pHost = [string]$prof.host
    $pPort = [int]$prof.port
    $ob = Build-SubXrayOutboundObject $prof "proxy"
    if ($null -eq $ob) {
        throw "invalid_subscription_outbound"
    }
    $obsJson = (@( $ob, [ordered]@{ tag = "direct"; protocol = "freedom" } ) | ConvertTo-Json -Depth 12 -Compress)
    return [ordered]@{
        prof          = $prof
        host          = $pHost
        port          = $pPort
        outboundsJson = $obsJson
    }
}

function Prepare-XrayRuntimeConfig([bool]$vpnOn) {
    try {
        $info = Build-XrayInboundsInfo
        $inbounds = @($info.inbounds)

        if (-not $vpnOn) {
            $inboundsJson = "[" + ($inbounds -join ",") + "]"
            $json = '{{"log":{{"loglevel":"warning","access":"none"}},"inbounds":{0},"outbounds":[{{"tag":"direct","protocol":"freedom"}}]}}' -f $inboundsJson
            [System.IO.File]::WriteAllText($xrayRuntimeCfg, $json, $utf8NoBom)
            Set-AdminOnlyFileAcl $xrayRuntimeCfg
            return $xrayRuntimeCfg
        }

        $actProf = Get-ActiveProfile
        if ($null -eq $actProf) {
            throw "no_subscription_nodes"
        }

        $inbounds += '{"tag":"api-in","listen":"127.0.0.1","port":10819,"protocol":"dokodemo-door","settings":{"address":"127.0.0.1"}}'
        $inboundsJson = "[" + ($inbounds -join ",") + "]"

        $built = Build-XrayOutboundsForProfile $actProf
        $prof = $built.prof
        $script:vpnServerHost = $built.host
        $script:vpnServerPort = $built.port

        $routingJson = Build-XrayRoutingRules $info.proxyTags $info.directTags $true

        $dnsServers = @(
            '{"address":"https://1.1.1.1/dns-query","skipFallback":false}',
            '{"address":"https://8.8.8.8/dns-query","skipFallback":false}'
        )
        if ([bool]$script:state.bypass_ru) {
            $ruDns = if ($script:cachedLocalDns -match '^\d{1,3}(\.\d{1,3}){3}$') { $script:cachedLocalDns } else { "77.88.8.8" }
            $ruDnsDomains = @("domain:ru", "domain:su", "domain:xn--p1ai")
            if (Test-Path (Join-Path $binDir "geosite.dat")) {
                $ruDnsDomains += "geosite:category-ru"
                $ruDnsDomains += "geosite:category-gov-ru"
            }
            $dnsServers += ('{{"address":"{0}","domains":{1},"skipFallback":true}}' -f (Escape-JsonAscii $ruDns), (Format-JsonStringArray $ruDnsDomains))
        }
        $dnsJson = '{{"queryStrategy":"UseIPv4","servers":[{0}]}}' -f ($dnsServers -join ",")
        $accessLogEsc = Escape-JsonAscii $xrayAccessLog

        $json = '{{"log":{{"loglevel":"warning","access":"{3}"}},"dns":{4},"stats":{{}},"metrics":{{"tag":"metrics_out","listen":"127.0.0.1:10814"}},"api":{{"tag":"api","services":["RoutingService"]}},"policy":{{"system":{{"statsOutboundUplink":true,"statsOutboundDownlink":true}},"levels":{{"0":{{"handshake":15,"connIdle":300,"uplinkOnly":8,"downlinkOnly":15,"bufferSize":512}}}}}},"inbounds":{0},"outbounds":{1},"routing":{2}}}' -f `
            $inboundsJson, $built.outboundsJson, $routingJson, $accessLogEsc, $dnsJson

        [System.IO.File]::WriteAllText($xrayRuntimeCfg, $json, $utf8NoBom)
        Set-AdminOnlyFileAcl $xrayRuntimeCfg
        Write-DaemonLog "Prepared xray runtime config (vpn=$vpnOn, profile=$($prof.id), port=$($prof.port), proxyTags=$($info.proxyTags.Count), directTags=$($info.directTags.Count))"
        return $xrayRuntimeCfg
    } catch {
        if ($vpnOn) {
            Write-DaemonLog "ERROR building xray.runtime.json for VPN mode (aborting to prevent direct leak): $_"
            return $null
        }
        Write-DaemonLog "ERROR building xray.runtime.json (direct mode), falling back: $_"
        return $xrayDirectCfg
    }
}

function Hot-UpdateXrayRouting {
    if (-not $script:vpnEnabled) { return $true }
    if ($null -eq $script:xrayProc -or $script:xrayProc.HasExited) { return $false }
    if (-not (Test-PortListening 10819)) { return $false }
    try {
        $info = Build-XrayInboundsInfo
        $routingJson = Build-XrayRoutingRules $info.proxyTags $info.directTags $true
        $rulesPayload = '{{"routing":{0}}}' -f $routingJson
        [System.IO.File]::WriteAllText($xrayRulesCfg, $rulesPayload, $utf8NoBom)
        Set-AdminOnlyFileAcl $xrayRulesCfg
        $apiOut = & $xrayExe api adrules -s 127.0.0.1:10819 -t 3 $xrayRulesCfg 2>&1
        if ($LASTEXITCODE -eq 0) {
            Write-DaemonLog "Hot-updated xray routing rules (proxyTags=$($info.proxyTags.Count), directTags=$($info.directTags.Count))"
            return $true
        }
        Write-DaemonLog "WARNING: xray api adrules failed (exit=$LASTEXITCODE): $($apiOut -join ' ')"
        return $false
    } catch {
        Write-DaemonLog "WARNING: Hot-UpdateXrayRouting exception: $_"
        return $false
    }
}

function Build-Hy2SingBoxOutboundObject($prof, [string]$tag = "hy2") {
    if ($null -eq $prof -or $prof.is_sub -ne $true -or $prof.network -ne "hy2_udp") {
        return $null
    }
    $parsedNode = Parse-SubscriptionUri ([string]$prof.uri) ([string]$prof.sub_id) 0
    if ($null -eq $parsedNode) { return $null }
    $hy2Pass = [string]$parsedNode.info.user
    if ([string]::IsNullOrWhiteSpace($hy2Pass)) { return $null }
    $qMap = $parsedNode.info.query
    $sniStr = if ($qMap["sni"]) { $qMap["sni"] } else { [string]$prof.host }
    $isInsecure = ($qMap["insecure"] -eq "1" -or $qMap["insecure"] -eq "true" -or $qMap["allowinsecure"] -eq "1" -or $qMap["allowinsecure"] -eq "true")
    $tlsObj = [ordered]@{ enabled = $true; server_name = $sniStr; alpn = @("h3") }
    if ($isInsecure) { $tlsObj.insecure = $true }
    $hy2Ob = [ordered]@{
        type        = "hysteria2"
        tag         = $tag
        server      = [string]$prof.host
        server_port = [int]$prof.port
        up_mbps     = 100
        down_mbps   = 200
        password    = $hy2Pass
        tls         = $tlsObj
    }
    $obfsType = if ($qMap["obfs"]) { ([string]$qMap["obfs"]).Trim().ToLowerInvariant() } else { "" }
    $obfsPwd  = if ($qMap["obfs-password"]) { [string]$qMap["obfs-password"] } else { "" }
    if ($obfsType -eq "salamander" -and (-not [string]::IsNullOrWhiteSpace($obfsPwd))) {
        $hy2Ob.obfs = [ordered]@{ type = "salamander"; password = $obfsPwd }
    }
    return $hy2Ob
}

function Build-Hy2SingBoxConfigJson($prof, [int]$socksPort, [int]$httpPort) {
    $inbs = @()
    if ($socksPort -gt 0) {
        $inbs += [ordered]@{ type = "socks"; tag = "socks-in"; listen = "127.0.0.1"; listen_port = $socksPort }
    }
    if ($httpPort -gt 0) {
        $inbs += [ordered]@{ type = "http"; tag = "http-in"; listen = "127.0.0.1"; listen_port = $httpPort }
    }

    $hy2Ob = Build-Hy2SingBoxOutboundObject $prof "hy2"
    if ($null -eq $hy2Ob) {
        throw "no_subscription_hy2_profile"
    }
    return ([ordered]@{ log = [ordered]@{ level = "warn" }; inbounds = $inbs; outbounds = @( $hy2Ob ); route = [ordered]@{ final = "hy2" } } | ConvertTo-Json -Depth 10 -Compress)
}

function Stop-Hy2Relay {
    if ($null -ne $script:hy2Proc) {
        if (-not $script:hy2Proc.HasExited) {
            Write-DaemonLog "Stopping Hysteria2 relay PID=$($script:hy2Proc.Id)"
            Stop-Process -Id $script:hy2Proc.Id -Force -ErrorAction SilentlyContinue
            try { $script:hy2Proc.WaitForExit(2000) | Out-Null } catch {}
        }
        try { $script:hy2Proc.Dispose() } catch {}
    }
    try {
        Get-CimInstance Win32_Process -ErrorAction SilentlyContinue | Where-Object {
            $_.ExecutablePath -eq $sbExe -and $_.CommandLine -and ($_.CommandLine -match 'hy2-relay\.json')
        } | ForEach-Object {
            Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue
        }
    } catch {}
    $script:hy2Proc = $null
    $hy2Dl = (Get-MonoSec) + 1.5
    while ((Get-MonoSec) -lt $hy2Dl) {
        if (-not (Test-PortListening 10895)) { break }
        Start-Sleep -Milliseconds 30
    }
}

function Start-Hy2Relay($prof) {
    Stop-Hy2Relay
    Rotate-LogFile "$logDir\hy2.log" 1048576
    Rotate-LogFile "$logDir\hy2.err.log" 1048576
    $json = Build-Hy2SingBoxConfigJson $prof 10895 0
    [System.IO.File]::WriteAllText($hy2Cfg, $json, $utf8NoBom)
    Set-AdminOnlyFileAcl $hy2Cfg
    $p = Start-Process -FilePath $sbExe `
        -ArgumentList @("run", "-c", $hy2Cfg) `
        -WorkingDirectory $binDir `
        -WindowStyle Hidden `
        -RedirectStandardOutput "$logDir\hy2.log" `
        -RedirectStandardError "$logDir\hy2.err.log" `
        -PassThru
    if ($null -eq $p) {
        Write-DaemonLog "ERROR: Failed to launch Hysteria2 relay process."
        return $null
    }
    try { $p.PriorityClass = [System.Diagnostics.ProcessPriorityClass]::AboveNormal } catch {}
    $script:hy2Proc = $p
    Write-DaemonLog "Started Hysteria2 relay PID=$($p.Id) on 127.0.0.1:10895"
    $deadlineMono = (Get-MonoSec) + 5.0
    while ((Get-MonoSec) -lt $deadlineMono) {
        if ($p.HasExited) {
            Write-DaemonLog "ERROR: Hysteria2 relay exited prematurely with code $($p.ExitCode)"
            try { $p.Dispose() } catch {}
            $script:hy2Proc = $null
            return $null
        }
        if (Test-PortListening 10895) {
            return $p
        }
        Start-Sleep -Milliseconds 60
    }
    Write-DaemonLog "WARNING: Timed out waiting for Hysteria2 relay 127.0.0.1:10895; stopping hung process."
    try { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue } catch {}
    try { $p.Dispose() } catch {}
    $script:hy2Proc = $null
    return $null
}

function Test-ProxyPayload36K([string]$proxyUrl, [int]$timeoutMs = 5500) {
    foreach ($pUrl in @($script:probe36kPrimaryUrl, $script:probe36kFallbackUrl)) {
        $resp = $null
        $stream = $null
        try {
            $req = [System.Net.HttpWebRequest]::Create($pUrl)
            $req.Method = "GET"
            $req.Proxy = New-Object System.Net.WebProxy($proxyUrl)
            $req.KeepAlive = $false
            $req.AllowAutoRedirect = $false
            $req.Timeout = $timeoutMs
            $req.ReadWriteTimeout = $timeoutMs
            $resp = $req.GetResponse()
            $stream = $resp.GetResponseStream()
            $buf = New-Object byte[] 8192
            $total = 0
            $deadline = (Get-Date).AddMilliseconds($timeoutMs)
            while ((Get-Date) -lt $deadline) {
                $n = $stream.Read($buf, 0, $buf.Length)
                if ($n -le 0) { break }
                $total += $n
                if ($total -ge $script:probe36kMinBytes) { return $true }
            }
        } catch {
            try {
                $ex = $_.Exception
                if ($null -ne $ex -and $ex -is [System.Net.WebException] -and $null -ne $ex.Response) { $ex.Response.Close() }
                elseif ($null -ne $ex -and $null -ne $ex.InnerException -and $ex.InnerException -is [System.Net.WebException] -and $null -ne $ex.InnerException.Response) { $ex.InnerException.Response.Close() }
            } catch {}
        } finally {
            if ($null -ne $stream) { try { $stream.Close() } catch {} }
            if ($null -ne $resp) { try { $resp.Close() } catch {} }
        }
    }
    return $false
}

function Get-CapturedDomainsJson {
    $now = Get-Date
    if ($script:domCaptureActive) {
        $elapsed = ($now - $script:domCaptureStartedAt).TotalSeconds
        if ($elapsed -ge 35) {
            $script:domCaptureActive = $false
        }
    }
    $remSec = 0
    if ($script:domCaptureActive) {
        $remSec = [int][Math]::Max(0, [Math]::Ceiling(30 - ($now - $script:domCaptureStartedAt).TotalSeconds))
        if ($remSec -le 0) { $script:domCaptureActive = $false }
    }

    $stats = @{}
    $seq = 0
    $ignoreSet = @{
        "gstatic.com" = $true
        "www.gstatic.com" = $true
        "cp.cloudflare.com" = $true
        "api.ipify.org" = $true
        "speed.cloudflare.com" = $true
        "ajax.googleapis.com" = $true
    }

    if ($script:domCaptureStartedAt -gt [DateTime]::MinValue -and (Test-Path -LiteralPath $xrayAccessLog)) {
        $fs = $null
        $sr = $null
        try {
            $fs = [System.IO.FileStream]::new($xrayAccessLog, [System.IO.FileMode]::Open, [System.IO.FileAccess]::Read, [System.IO.FileShare]::ReadWrite)
            $off = $script:domCaptureStartOffset
            if ($off -lt 0 -or $off -gt $fs.Length) { $off = 0 }
            [void]$fs.Seek($off, [System.IO.SeekOrigin]::Begin)
            $sr = New-Object System.IO.StreamReader($fs, [System.Text.Encoding]::UTF8)
            $rawText = $sr.ReadToEnd()
            if (-not [string]::IsNullOrEmpty($rawText)) {
                $rx = [regex]'accepted\s+(?:tcp:|udp:|http://|https://|//)?([a-zA-Z0-9-]+(?:\.[a-zA-Z0-9-]+)+)(?::\d+|/|\s).*?\[[^\]]*(?:->|>>)\s*(proxy|direct)\]'
                foreach ($line in ($rawText -split "`n")) {
                    $m = $rx.Match($line)
                    if (-not $m.Success) { continue }
                    $dom = $m.Groups[1].Value.ToLowerInvariant().TrimEnd('.')
                    if ($dom.StartsWith("www.") -and $dom.Length -gt 4) { $dom = $dom.Substring(4) }
                    if ($dom -match '^\d+(\.\d+){3}$') { continue }
                    if ($ignoreSet.ContainsKey($dom)) { continue }
                    $rt = $m.Groups[2].Value.ToLowerInvariant()
                    $seq++
                    if ($stats.ContainsKey($dom)) {
                        $stats[$dom].route = $rt
                        $stats[$dom].count++
                        $stats[$dom].seq = $seq
                    } else {
                        $stats[$dom] = @{ domain = $dom; route = $rt; count = 1; seq = $seq }
                    }
                }
            }
        } catch {
        } finally {
            if ($null -ne $sr) { try { $sr.Dispose() } catch {} }
            if ($null -ne $fs) { try { $fs.Dispose() } catch {} }
        }
    }

    $sorted = @($stats.Values | Sort-Object -Property seq -Descending | Select-Object -First 40)
    $itemParts = @()
    foreach ($it in $sorted) {
        $itemParts += ('{{"domain":"{0}","route":"{1}","count":{2}}}' -f (Escape-JsonAscii ([string]$it.domain)), (Escape-JsonAscii ([string]$it.route)), ([int]$it.count))
    }
    $actStr = if ($script:domCaptureActive) { "true" } else { "false" }
    return ('{{"active":{0},"remaining_sec":{1},"items":[{2}]}}' -f $actStr, $remSec, ($itemParts -join ","))
}

function Fetch-DiagTextSafe([string]$url, [string]$proxyUrl = "", [int]$timeoutMs = 4000) {
    $resp = $null
    $sr = $null
    try {
        $req = [System.Net.HttpWebRequest]::Create($url)
        $req.Method = "GET"
        if ([string]::IsNullOrWhiteSpace($proxyUrl)) {
            $req.Proxy = $null
        } else {
            $req.Proxy = New-Object System.Net.WebProxy($proxyUrl)
        }
        $req.UserAgent = "UnityMeshVPN/2.6"
        $req.KeepAlive = $false
        $req.AllowAutoRedirect = $true
        $req.Timeout = $timeoutMs
        $req.ReadWriteTimeout = $timeoutMs
        $resp = $req.GetResponse()
        $sr = New-Object System.IO.StreamReader($resp.GetResponseStream(), [System.Text.Encoding]::UTF8)
        return ($sr.ReadToEnd()).Trim()
    } catch {
        try {
            $ex = $_.Exception
            if ($null -ne $ex -and $ex -is [System.Net.WebException] -and $null -ne $ex.Response) { $ex.Response.Close() }
            elseif ($null -ne $ex -and $null -ne $ex.InnerException -and $ex.InnerException -is [System.Net.WebException] -and $null -ne $ex.InnerException.Response) { $ex.InnerException.Response.Close() }
        } catch {}
        return ""
    } finally {
        if ($null -ne $sr) { try { $sr.Dispose() } catch {} }
        if ($null -ne $resp) { try { $resp.Close() } catch {} }
    }
}

function Invoke-LeakAndIpCheckJson {
    $vpnIp = ""
    $vpnLoc = ""
    if ($script:vpnEnabled -and (Test-PortListening 10813)) {
        foreach ($u in @("https://api.ipify.org", "https://icanhazip.com")) {
            $cand = (Fetch-DiagTextSafe $u "http://127.0.0.1:10813" 4000).Trim()
            if ($cand -match '^\d{1,3}(\.\d{1,3}){3}$') { $vpnIp = $cand; break }
        }
        $traceVpn = Fetch-DiagTextSafe "https://1.1.1.1/cdn-cgi/trace" "http://127.0.0.1:10813" 4000
        if ($traceVpn -match '(?m)^loc=([A-Z]{2})') {
            $vpnLoc = $Matches[1]
        }
        if ([string]::IsNullOrWhiteSpace($vpnIp) -and $traceVpn -match '(?m)^ip=([^\r\n]+)') {
            $vpnIp = $Matches[1].Trim()
        }
    }

    $directIp = ""
    foreach ($du in @("https://api.ipify.org", "https://icanhazip.com")) {
        $candDir = (Fetch-DiagTextSafe $du "" 4000).Trim()
        if ($candDir -match '^\d{1,3}(\.\d{1,3}){3}$' -and $candDir -notmatch '^(127\.|0\.)') {
            $directIp = $candDir
            break
        }
    }
    if ([string]::IsNullOrWhiteSpace($directIp)) {
        $traceDirect = Fetch-DiagTextSafe "https://1.1.1.1/cdn-cgi/trace" "" 4000
        if ($traceDirect -match '(?m)^ip=([^\r\n]+)') {
            $candDir = $Matches[1].Trim()
            if ($candDir -match '^\d{1,3}(\.\d{1,3}){3}$' -and $candDir -notmatch '^(127\.|0\.)') {
                $directIp = $candDir
            }
        }
    }

    $isFullVpn = [bool]$script:state.full_vpn
    $splitOk = if ($isFullVpn) {
        ($script:vpnEnabled -and (-not [string]::IsNullOrWhiteSpace($vpnIp)))
    } else {
        ($script:vpnEnabled -and (-not [string]::IsNullOrWhiteSpace($vpnIp)) -and (-not [string]::IsNullOrWhiteSpace($directIp)) -and ($vpnIp -ne $directIp))
    }

    $xrayDohOk = $false
    if (Test-Path -LiteralPath $xrayRuntimeCfg) {
        try {
            $xrRaw = [System.IO.File]::ReadAllText($xrayRuntimeCfg, $utf8NoBom)
            $xrayDohOk = $xrRaw.Contains("1.1.1.1/dns-query")
        } catch {}
    }
    $sbPlan = Get-ActiveTunPlan
    $sbRunning = ($null -ne $script:sbProc -and (-not $script:sbProc.HasExited))
    $sbDohOk = -not [bool]$sbPlan.need_singbox
    if ($sbRunning -and (Test-Path -LiteralPath $sbRuntimeCfg)) {
        try {
            $sbRaw = [System.IO.File]::ReadAllText($sbRuntimeCfg, $utf8NoBom)
            $sbDohOk = $sbRaw.Contains("dns-remote") -and $sbRaw.Contains('"final":"dns-remote"')
        } catch { $sbDohOk = $false }
    }
    $dohOk = ($script:vpnEnabled -and $xrayDohOk -and $sbDohOk)

    $ipv6State = "ok"
    $ipv6Note = "IPv6 неактивен — утечки нет"
    try {
        $hasGlobalV6 = @(Get-NetIPAddress -AddressFamily IPv6 -ErrorAction SilentlyContinue | Where-Object {
            $_.AddressState -eq 'Preferred' -and $_.IPAddress -and ($_.IPAddress -notmatch '^(::1|fe80:|fc|fd)')
        }).Count -gt 0
        if ($hasGlobalV6) {
            $v6Out = (& curl.exe -6 --noproxy '*' -sS --connect-timeout 2 --max-time 3 "https://api64.ipify.org" 2>$null)
            $v6Str = if ($v6Out) { ([string](@($v6Out) -join '')).Trim() } else { "" }
            if ($LASTEXITCODE -eq 0 -and $v6Str -match ':') {
                $ipv6State = "warn"
                $ipv6Note = "Прямой IPv6 активен ($v6Str)"
            } else {
                $ipv6Note = "Прямой выход по IPv6 недоступен"
            }
        }
    } catch {}

    $gsDate = "нет"
    $giDate = "нет"
    $gsPath = Join-Path $binDir "geosite.dat"
    $giPath = Join-Path $binDir "geoip.dat"
    if (Test-Path -LiteralPath $gsPath) {
        try { $gsDate = (Get-Item -LiteralPath $gsPath).LastWriteTime.ToString("dd.MM.yyyy") } catch {}
    }
    if (Test-Path -LiteralPath $giPath) {
        try { $giDate = (Get-Item -LiteralPath $giPath).LastWriteTime.ToString("dd.MM.yyyy") } catch {}
    }
    $geoUpdating = ($null -ne $script:geodataWorkerProc -and (-not $script:geodataWorkerProc.HasExited))
    $geoRes = ""
    if (Test-Path -LiteralPath $script:geodataLastResultPath) {
        try { $geoRes = ([System.IO.File]::ReadAllText($script:geodataLastResultPath, $utf8NoBom)).Trim() } catch {}
    }

    $b = { param([bool]$v) if ($v) { "true" } else { "false" } }
    return ('{{"vpn_enabled":{0},"full_vpn":{12},"vpn_ip":"{1}","vpn_loc":"{2}","direct_ip":"{3}","split_ok":{4},"doh_ok":{5},"ipv6_state":"{6}","ipv6_note":"{7}","geosite_date":"{8}","geoip_date":"{9}","geodata_updating":{10},"geodata_result":"{11}"}}' -f `
        (& $b ([bool]$script:vpnEnabled)),
        (Escape-JsonAscii $vpnIp),
        (Escape-JsonAscii $vpnLoc),
        (Escape-JsonAscii $directIp),
        (& $b $splitOk),
        (& $b $dohOk),
        (Escape-JsonAscii $ipv6State),
        (Escape-JsonAscii $ipv6Note),
        (Escape-JsonAscii $gsDate),
        (Escape-JsonAscii $giDate),
        (& $b $geoUpdating),
        (Escape-JsonAscii $geoRes),
        (& $b $isFullVpn))
}

function Test-ProfileLive($prof) {
    $freePorts = @([UnityMeshFastProber]::FindFreeLoopbackPorts(1, 10898, 10935))
    $probePort = if ($freePorts.Count -gt 0) { [int]$freePorts[0] } else { 10898 }
    $pDir = Ensure-AdminOnlyProbeDir
    $probeCfg = Join-Path $pDir "probe.json"
    $p = $null
    $ok = $false
    try {
        if ($prof.network -eq "hy2_udp") {
            $cfgJson = Build-Hy2SingBoxConfigJson $prof 0 $probePort
            [System.IO.File]::WriteAllText($probeCfg, $cfgJson, $utf8NoBom)
            Set-AdminOnlyFileAcl $probeCfg
            $p = Start-Process -FilePath $sbExe `
                -ArgumentList @("run", "-c", $probeCfg) `
                -WorkingDirectory $binDir `
                -WindowStyle Hidden `
                -PassThru
        } else {
            $built = Build-XrayOutboundsForProfile $prof
            if ([string]$built.prof.id -ne [string]$prof.id) { return $false }

            $cfgJson = '{{"log":{{"loglevel":"none"}},"inbounds":[{{"tag":"probe-http","listen":"127.0.0.1","port":{0},"protocol":"http"}}],"outbounds":{1},"routing":{{"domainStrategy":"AsIs","rules":[{{"type":"field","inboundTag":["probe-http"],"outboundTag":"proxy"}}]}} }}' -f `
                $probePort, $built.outboundsJson
            [System.IO.File]::WriteAllText($probeCfg, $cfgJson, $utf8NoBom)
            Set-AdminOnlyFileAcl $probeCfg

            $p = Start-Process -FilePath $xrayExe `
                -ArgumentList @("run", "-c", $probeCfg) `
                -WorkingDirectory $binDir `
                -WindowStyle Hidden `
                -PassThru
        }
        if ($null -eq $p) { return $false }

        $deadline = (Get-Date).AddSeconds(3)
        while ((Get-Date) -lt $deadline) {
            if ($p.HasExited) { break }
            if (Test-PortListening $probePort) { break }
            Start-Sleep -Milliseconds 60
        }
        if (-not $p.HasExited -and (Test-PortListening $probePort)) {
            foreach ($probeUrl in @("http://www.gstatic.com/generate_204", "http://cp.cloudflare.com/generate_204")) {
                try {
                    $req = [System.Net.HttpWebRequest]::Create($probeUrl)
                    $req.Method = "GET"
                    $req.Proxy = New-Object System.Net.WebProxy("http://127.0.0.1:$probePort")
                    $req.KeepAlive = $false
                    $req.AllowAutoRedirect = $false
                    $req.Timeout = 3500
                    $req.ReadWriteTimeout = 3500
                    $sw = [System.Diagnostics.Stopwatch]::StartNew()
                    $resp = $req.GetResponse()
                    $sw.Stop()
                    if ($null -ne $resp) {
                        $resp.Close()
                        if (Test-ProxyPayload36K "http://127.0.0.1:$probePort" 5500) {
                            $ok = $true
                            $script:lastLiveProbeRttMs = [int][Math]::Max(1, $sw.ElapsedMilliseconds)
                        } else {
                            Write-DaemonLog "Profile $($prof.id) passed 204 but failed 36KB payload check (possible TSPU cutoff)"
                        }
                        break
                    }
                } catch {
                    if ($_.Exception -is [System.Net.WebException] -and $null -ne $_.Exception.Response) {
                        try { $_.Exception.Response.Close() } catch {}
                    }
                }
            }
        }
    } catch {
        $ok = $false
    } finally {
        if ($null -ne $p) {
            if (-not $p.HasExited) {
                Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
                try { $p.WaitForExit(1500) | Out-Null } catch {}
            }
            try { $p.Dispose() } catch {}
        }
        if (Test-Path -LiteralPath $probeCfg) {
            Remove-Item -LiteralPath $probeCfg -Force -ErrorAction SilentlyContinue
        }
    }
    return $ok
}

function Get-ProfileTier($prof) {
    if ($null -eq $prof) { return 3 }
    return 1
}

function Select-FastestProfileParallel([array]$candidates, [int]$timeoutMs = 7500, [switch]$ReturnAll) {
    $validCands = @($candidates | Where-Object { $null -ne $_ })
    if ($validCands.Count -eq 0) {
        if ($ReturnAll) { return @{ winner = $null; results = @{} } }
        return $null
    }
    if ($validCands.Count -eq 1 -and (-not $ReturnAll)) {
        $onlyCand = $validCands[0]
        if (Test-ProfileLive $onlyCand) {
            $rtt1 = [int]$script:lastLiveProbeRttMs
            Record-ProfileProbeResult $onlyCand.id $true $rtt1 "race" -1
            if ($onlyCand.is_sub -eq $true) { $onlyCand.rtt_ms = $rtt1 }
            $t1 = Get-ProfileTier $onlyCand
            $s1 = Get-SmartProfileScore $onlyCand $rtt1 0
            return @{ prof = $onlyCand; rtt = $rtt1; payload_ms = -1; tier = $t1; score = $s1 }
        }
        Record-ProfileProbeResult $onlyCand.id $false -1 "race" -1
        return $null
    }

    $freePorts = @([UnityMeshFastProber]::FindFreeLoopbackPorts($validCands.Count, 10898, 10965))
    if ($freePorts.Count -eq 0) {
        if ($ReturnAll) { return @{ winner = $null; results = @{} } }
        return $null
    }

    $xrayInbounds = New-Object System.Collections.Generic.List[object]
    $xrayOutbounds = New-Object System.Collections.Generic.List[object]
    $xrayRules = New-Object System.Collections.Generic.List[object]
    $hy2Inbounds = New-Object System.Collections.Generic.List[object]
    $hy2Outbounds = New-Object System.Collections.Generic.List[object]
    $hy2Rules = New-Object System.Collections.Generic.List[object]
    $raceSlots = New-Object System.Collections.Generic.List[object]

    $portIdx = 0
    $k = 0
    foreach ($cand in $validCands) {
        if ($portIdx -ge $freePorts.Count) { break }
        $probePort = [int]$freePorts[$portIdx]
        if ($cand.network -eq "hy2_udp") {
            try {
                $hy2Ob = Build-Hy2SingBoxOutboundObject $cand ("hy2-" + $k)
                if ($null -eq $hy2Ob) { continue }
                $inTag = "http-in-" + $k
                $hy2Inbounds.Add([ordered]@{ type = "http"; tag = $inTag; listen = "127.0.0.1"; listen_port = $probePort })
                $hy2Outbounds.Add($hy2Ob)
                $hy2Rules.Add([ordered]@{ inbound = [string[]]@($inTag); outbound = ("hy2-" + $k) })
                $raceSlots.Add(@{ prof = $cand; port = $probePort })
                $portIdx++
                $k++
            } catch {}
        } else {
            try {
                $xOb = Build-SubXrayOutboundObject $cand ("proxy-" + $k)
                if ($null -eq $xOb) { continue }
                $inTag = "probe-in-" + $k
                $xrayInbounds.Add([ordered]@{ tag = $inTag; listen = "127.0.0.1"; port = $probePort; protocol = "http" })
                $xrayOutbounds.Add($xOb)
                $xrayRules.Add([ordered]@{ type = "field"; inboundTag = [string[]]@($inTag); outboundTag = ("proxy-" + $k) })
                $raceSlots.Add(@{ prof = $cand; port = $probePort })
                $portIdx++
                $k++
            } catch {}
        }
    }

    if ($raceSlots.Count -eq 0) {
        if ($ReturnAll) { return @{ winner = $null; results = @{} } }
        return $null
    }

    $pDir = Ensure-AdminOnlyProbeDir
    $xrayProbeCfg = Join-Path $pDir "probe_xray_multi.json"
    $hy2ProbeCfg = Join-Path $pDir "probe_hy2_multi.json"
    $xrayProbeProc = $null
    $hy2ProbeProc = $null
    $winner = $null
    $completedById = @{}
    $completed = New-Object System.Collections.ArrayList

    try {
        if ($xrayInbounds.Count -gt 0) {
            $xrayOutbounds.Add([ordered]@{ tag = "direct"; protocol = "freedom" })
            $xrayObj = [ordered]@{
                log       = [ordered]@{ loglevel = "none" }
                inbounds  = [object[]]$xrayInbounds.ToArray()
                outbounds = [object[]]$xrayOutbounds.ToArray()
                routing   = [ordered]@{
                    domainStrategy = "AsIs"
                    rules          = [object[]]$xrayRules.ToArray()
                }
            }
            $xrayJson = ($xrayObj | ConvertTo-Json -Depth 14 -Compress)
            [System.IO.File]::WriteAllText($xrayProbeCfg, $xrayJson, $utf8NoBom)
            Set-AdminOnlyFileAcl $xrayProbeCfg
            $xrayProbeProc = Start-Process -FilePath $xrayExe `
                -ArgumentList @("run", "-c", $xrayProbeCfg) `
                -WorkingDirectory $binDir `
                -WindowStyle Hidden `
                -PassThru
        }
        if ($hy2Inbounds.Count -gt 0) {
            $sbObj = [ordered]@{
                log       = [ordered]@{ level = "warn" }
                inbounds  = [object[]]$hy2Inbounds.ToArray()
                outbounds = [object[]]$hy2Outbounds.ToArray()
                route     = [ordered]@{
                    rules = [object[]]$hy2Rules.ToArray()
                    final = [string]$hy2Outbounds[0].tag
                }
            }
            $sbJson = ($sbObj | ConvertTo-Json -Depth 12 -Compress)
            [System.IO.File]::WriteAllText($hy2ProbeCfg, $sbJson, $utf8NoBom)
            Set-AdminOnlyFileAcl $hy2ProbeCfg
            $hy2ProbeProc = Start-Process -FilePath $sbExe `
                -ArgumentList @("run", "-c", $hy2ProbeCfg) `
                -WorkingDirectory $binDir `
                -WindowStyle Hidden `
                -PassThru
        }

        [int[]]$portsArr = @($raceSlots | ForEach-Object { [int]$_.port })
        $raceRaw = [UnityMeshFastProber]::RaceHttpProxies(
            $portsArr,
            $script:probe36kPrimaryUrl,
            $script:probe36kFallbackUrl,
            "http://www.gstatic.com/generate_204",
            "https://www.gstatic.com/generate_204",
            [int]$script:probe36kMinBytes,
            $timeoutMs,
            1100
        )

        for ($i = 0; $i -lt $raceSlots.Count; $i++) {
            $cleanRtt = if ($null -ne $raceRaw -and ($i * 2) -lt $raceRaw.Count) { [int]$raceRaw[$i * 2] } else { -1 }
            $payloadMs = if ($null -ne $raceRaw -and ($i * 2 + 1) -lt $raceRaw.Count) { [int]$raceRaw[$i * 2 + 1] } else { -1 }
            $cand = $raceSlots[$i].prof
            if ($cleanRtt -gt 0 -and $payloadMs -gt 0) {
                Record-ProfileProbeResult $cand.id $true $cleanRtt "race" $payloadMs
                if ($cand.is_sub -eq $true) { $cand.rtt_ms = $cleanRtt }
                $tier = Get-ProfileTier $cand
                $score = Get-SmartProfileScore $cand $cleanRtt $payloadMs
                $entry = @{ prof = $cand; rtt = $cleanRtt; payload_ms = $payloadMs; tier = $tier; score = $score }
                [void]$completed.Add($entry)
                $completedById[[string]$cand.id] = $entry
            }
        }

        if ($completed.Count -gt 0) {
            $sortedWins = @($completed | Sort-Object @{ Expression = { [int]$_.score } }, @{ Expression = { [int]$_.rtt } })
            $winner = $sortedWins[0]
            Write-DaemonLog "Parallel race compared $($completed.Count)/$($raceSlots.Count) contenders; winner=$($winner.prof.id) rtt=$($winner.rtt)ms payload=$($winner.payload_ms)ms score=$($winner.score)"
        }
    } catch {
        Write-DaemonLog "WARNING: Select-FastestProfileParallel exception: $_"
    } finally {
        if ($null -ne $xrayProbeProc) {
            if ($xrayProbeProc.HasExited) {
                try { Write-DaemonLog "WARNING: Parallel race xray.exe exited prematurely (code=$($xrayProbeProc.ExitCode))" } catch {}
            } else {
                Stop-Process -Id $xrayProbeProc.Id -Force -ErrorAction SilentlyContinue
                try { $xrayProbeProc.WaitForExit(800) | Out-Null } catch {}
            }
            try { $xrayProbeProc.Dispose() } catch {}
        }
        if ($null -ne $hy2ProbeProc) {
            if ($hy2ProbeProc.HasExited) {
                try { Write-DaemonLog "WARNING: Parallel race sing-box.exe exited prematurely (code=$($hy2ProbeProc.ExitCode))" } catch {}
            } else {
                Stop-Process -Id $hy2ProbeProc.Id -Force -ErrorAction SilentlyContinue
                try { $hy2ProbeProc.WaitForExit(800) | Out-Null } catch {}
            }
            try { $hy2ProbeProc.Dispose() } catch {}
        }
        if (Test-Path -LiteralPath $xrayProbeCfg) {
            Remove-Item -LiteralPath $xrayProbeCfg -Force -ErrorAction SilentlyContinue
        }
        if (Test-Path -LiteralPath $hy2ProbeCfg) {
            Remove-Item -LiteralPath $hy2ProbeCfg -Force -ErrorAction SilentlyContinue
        }
    }
    if ($ReturnAll) {
        return @{ winner = $winner; results = $completedById }
    }
    return $winner
}

function Sync-SystemClockIfSkewed {
    if (((Get-MonoSec) - $script:lastClockSyncMono) -lt 120.0) { return $false }
    $script:lastClockSyncAt = Get-Date
    $script:lastClockSyncMono = Get-MonoSec
    foreach ($url in @("http://www.gstatic.com/generate_204", "http://cp.cloudflare.com/generate_204")) {
        $resp = $null
        try {
            $req = [System.Net.HttpWebRequest]::Create($url)
            $req.Method = "HEAD"
            $req.Proxy = $null
            $req.KeepAlive = $false
            $req.AllowAutoRedirect = $false
            $req.Timeout = 3000
            $req.ReadWriteTimeout = 3000
            $resp = [System.Net.HttpWebResponse]$req.GetResponse()
            $dateHdr = $resp.Headers["Date"]
            if (-not [string]::IsNullOrWhiteSpace($dateHdr)) {
                [DateTimeOffset]$srvDto = [DateTimeOffset]::MinValue
                if ([DateTimeOffset]::TryParse($dateHdr, [System.Globalization.CultureInfo]::InvariantCulture, [System.Globalization.DateTimeStyles]::AssumeUniversal, [ref]$srvDto)) {
                    $srvUtc = $srvDto.UtcDateTime
                    $locUtc = [DateTime]::UtcNow
                    $diffSec = [Math]::Abs(($srvUtc - $locUtc).TotalSeconds)
                    if ($diffSec -gt 30 -and $srvUtc.Year -ge 2025) {
                        $newLocal = $srvUtc.ToLocalTime()
                        Set-Date -Date $newLocal | Out-Null
                        $script:lastClockSyncMono = Get-MonoSec
                        Write-DaemonLog (("Fixed system clock skew ({0:F0}s): " -f $diffSec) + $locUtc.ToString("o") + " -> " + $srvUtc.ToString("o"))
                        return $true
                    }
                    return $false
                }
            }
        } catch {
            try {
                $ex = $_.Exception
                if ($null -ne $ex -and $ex -is [System.Net.WebException] -and $null -ne $ex.Response) { $ex.Response.Close() }
                elseif ($null -ne $ex -and $null -ne $ex.InnerException -and $ex.InnerException -is [System.Net.WebException] -and $null -ne $ex.InnerException.Response) { $ex.InnerException.Response.Close() }
            } catch {}
        } finally {
            if ($null -ne $resp) { try { $resp.Close() } catch {} }
        }
    }
    return $false
}

function Test-NodesTcpFast([array]$nodes, [int]$timeoutMs = 1400) {
    $res = @{}
    if (-not $nodes -or $nodes.Count -eq 0) { return $res }

    $tcpNodes = New-Object System.Collections.Generic.List[object]
    foreach ($n in $nodes) {
        if ($null -eq $n) { continue }
        if ($n.network -eq "hy2_udp") {
            if ($null -eq $n.rtt_ms -or [int]$n.rtt_ms -eq 0) { $n.rtt_ms = -1 }
            $res[$n.id] = [int]$n.rtt_ms
            continue
        }
        $tcpNodes.Add($n)
    }
    if ($tcpNodes.Count -eq 0) { return $res }

    $socksPort = 0
    $sbBypassProc = $null
    $pDir = Ensure-AdminOnlyProbeDir
    $cfgPath = Join-Path $pDir "probe_tcp_bypass_sb.json"
    try {
        if ([bool]$script:state.full_vpn -and $script:vpnEnabled -and ($null -ne $script:sbProc -and (-not $script:sbProc.HasExited))) {
            $freePorts = @([UnityMeshFastProber]::FindFreeLoopbackPorts(1, 10898, 10965))
            if ($freePorts.Count -gt 0 -and [int]$freePorts[0] -gt 0) {
                $pSocks = [int]$freePorts[0]
                $dnsIp = if ($script:cachedLocalDns -match '^\d{1,3}(\.\d{1,3}){3}$') { $script:cachedLocalDns } else { "1.1.1.1" }
                $cfgObj = [ordered]@{
                    log       = [ordered]@{ level = "error" }
                    dns       = [ordered]@{
                        servers = @( [ordered]@{ tag = "dns-local"; type = "udp"; server = $dnsIp; server_port = 53 } )
                        final   = "dns-local"
                    }
                    inbounds  = @( [ordered]@{ type = "socks"; tag = "socks-probe"; listen = "127.0.0.1"; listen_port = $pSocks } )
                    outbounds = @( [ordered]@{ type = "direct"; tag = "direct" } )
                    route     = [ordered]@{
                        auto_detect_interface   = $true
                        default_domain_resolver = "dns-local"
                        final                   = "direct"
                    }
                }
                [System.IO.File]::WriteAllText($cfgPath, ($cfgObj | ConvertTo-Json -Depth 8 -Compress), $utf8NoBom)
                $sbBypassProc = Start-Process -FilePath $sbExe `
                    -ArgumentList @("run", "-c", $cfgPath) `
                    -WorkingDirectory $binDir `
                    -WindowStyle Hidden `
                    -PassThru
                $dlMono = (Get-MonoSec) + 2.0
                while ((Get-MonoSec) -lt $dlMono) {
                    if ($null -eq $sbBypassProc -or $sbBypassProc.HasExited) { break }
                    if (Test-PortListening $pSocks) {
                        $socksPort = $pSocks
                        break
                    }
                    Start-Sleep -Milliseconds 30
                }
            }
        }

        $cnt = $tcpNodes.Count
        $hostsArr = New-Object string[] $cnt
        $portsArr = New-Object int[] $cnt
        for ($i = 0; $i -lt $cnt; $i++) {
            $hostsArr[$i] = ([string]$tcpNodes[$i].host).Trim('[', ']')
            $portsArr[$i] = [int]$tcpNodes[$i].port
        }
        $rtts = [UnityMeshFastProber]::ProbeTcpBatch($hostsArr, $portsArr, $timeoutMs, $socksPort)
        for ($i = 0; $i -lt $cnt; $i++) {
            $ms = if ($null -ne $rtts -and $i -lt $rtts.Count) { [int]$rtts[$i] } else { -1 }
            $tcpNodes[$i].rtt_ms = $ms
            $res[$tcpNodes[$i].id] = $ms
        }
    } catch {
        Write-DaemonLog "WARNING: Test-NodesTcpFast exception: $_"
        foreach ($tn in $tcpNodes) {
            if (-not $res.ContainsKey($tn.id)) {
                $tn.rtt_ms = -1
                $res[$tn.id] = -1
            }
        }
    } finally {
        if ($null -ne $sbBypassProc) {
            if (-not $sbBypassProc.HasExited) {
                Stop-Process -Id $sbBypassProc.Id -Force -ErrorAction SilentlyContinue
                try { $sbBypassProc.WaitForExit(800) | Out-Null } catch {}
            }
            try { $sbBypassProc.Dispose() } catch {}
        }
        if (Test-Path -LiteralPath $cfgPath) {
            Remove-Item -LiteralPath $cfgPath -Force -ErrorAction SilentlyContinue
        }
    }
    return $res
}

function Get-AutoSelectableNodes([array]$nodes, [string]$excludeNodeId = "", [bool]$ignorePenalties = $false) {
    if (-not $nodes -or $nodes.Count -eq 0) { return @() }
    $blockedCountries = @("RU","BY","CN","IR","KP","AQ")

    $pool = @($nodes | Where-Object {
        $null -ne $_ -and
        $_.id -ne $excludeNodeId -and
        ($ignorePenalties -or (-not (Test-ProfilePenalized $_.id))) -and
        (-not [bool]$_.is_ru) -and
        ($blockedCountries -notcontains ([string]$_.country).ToUpperInvariant())
    })
    if ($pool.Count -gt 0) { return $pool }

    $pool = @($nodes | Where-Object {
        $null -ne $_ -and
        $_.id -ne $excludeNodeId -and
        (-not [bool]$_.is_ru) -and
        ($blockedCountries -notcontains ([string]$_.country).ToUpperInvariant())
    })
    if ($pool.Count -gt 0) { return $pool }

    if (-not [string]::IsNullOrEmpty($excludeNodeId)) {
        $pool = @($nodes | Where-Object {
            $null -ne $_ -and
            ($ignorePenalties -or (-not (Test-ProfilePenalized $_.id))) -and
            (-not [bool]$_.is_ru) -and
            ($blockedCountries -notcontains ([string]$_.country).ToUpperInvariant())
        })
        if ($pool.Count -gt 0) { return $pool }

        $pool = @($nodes | Where-Object {
            $null -ne $_ -and
            (-not [bool]$_.is_ru) -and
            ($blockedCountries -notcontains ([string]$_.country).ToUpperInvariant())
        })
        if ($pool.Count -gt 0) { return $pool }
    }

    $pool = @($nodes | Where-Object {
        $null -ne $_ -and
        $_.id -ne $excludeNodeId -and
        ($ignorePenalties -or (-not (Test-ProfilePenalized $_.id)))
    })
    if ($pool.Count -gt 0) { return $pool }

    $pool = @($nodes | Where-Object { $null -ne $_ -and $_.id -ne $excludeNodeId })
    if ($pool.Count -gt 0) { return $pool }

    return @($nodes | Where-Object { $null -ne $_ })
}

function Select-DiverseSubCandidates([array]$activePool, [int]$maxCount = 12) {
    $cands = New-Object System.Collections.ArrayList
    $seenIds = @{}
    if (-not $activePool -or $activePool.Count -eq 0) { return $cands }

    $euFastCountries = @("NL","DE","FI","SE","PL","EE","LV","LT","CZ","AT","CH","FR","GB","NO","DK","EU")

    # Bucket 1 (<=2): proven fast performers from prior race probes
    $proven = @($activePool | Where-Object {
        $null -ne $script:profileQuality -and
        $script:profileQuality.ContainsKey($_.id) -and
        [double]$script:profileQuality[$_.id].race_rtt_ema -gt 0.0 -and
        [double]$script:profileQuality[$_.id].race_rtt_ema -le 550.0 -and
        [int]$script:profileQuality[$_.id].ok_streak -ge 1 -and
        ($null -eq $script:profileFailStreak -or (-not $script:profileFailStreak.ContainsKey($_.id)) -or [int]$script:profileFailStreak[$_.id] -le 0)
    } | Sort-Object { [double]$script:profileQuality[$_.id].race_rtt_ema })
    $provenAdded = 0
    foreach ($pn in $proven) {
        if ($provenAdded -ge 2 -or $cands.Count -ge $maxCount) { break }
        if (-not $seenIds.ContainsKey($pn.id)) {
            [void]$cands.Add($pn)
            $seenIds[$pn.id] = $true
            $provenAdded++
        }
    }

    # Bucket 2 (<=5): fastest EU non-Vision, non-Bridge, non-Hy2 (max 2 per country; -10 tie-breaker for xhttp/trojan)
    $euNonVision = @($activePool | Where-Object {
        [int]$_.rtt_ms -gt 0 -and
        $_.network -ne "hy2_udp" -and
        (-not (Test-IsBridgeNode $_)) -and
        (-not ($_.scheme -eq "vless" -and [string]$_.uri -match '(?i)flow=xtls-rprx-vision')) -and
        ($euFastCountries -contains ([string]$_.country).ToUpperInvariant())
    } | Sort-Object {
        $tb = if ($_.scheme -eq "trojan" -or [string]$_.uri -match '(?i)type=(xhttp|splithttp)') { -10 } else { 0 }
        [int]$_.rtt_ms + $tb
    })
    $countryCnt = @{}
    $b2Added = 0
    foreach ($dn in $euNonVision) {
        if ($b2Added -ge 5 -or $cands.Count -ge $maxCount) { break }
        if ($seenIds.ContainsKey($dn.id)) { continue }
        $cKey = ([string]$dn.country).ToUpperInvariant()
        $cc = if ($countryCnt.ContainsKey($cKey)) { [int]$countryCnt[$cKey] } else { 0 }
        if ($cc -lt 2) {
            [void]$cands.Add($dn)
            $seenIds[$dn.id] = $true
            $countryCnt[$cKey] = $cc + 1
            $b2Added++
        }
    }

    # Bucket 3 (<=3): fastest EU Vision/Reality (max 2 per country)
    $euVision = @($activePool | Where-Object {
        [int]$_.rtt_ms -gt 0 -and
        $_.network -ne "hy2_udp" -and
        (-not (Test-IsBridgeNode $_)) -and
        ($euFastCountries -contains ([string]$_.country).ToUpperInvariant()) -and
        ($_.scheme -eq "vless" -and [string]$_.uri -match '(?i)(flow=xtls-rprx-vision|security=reality)')
    } | Sort-Object { [int]$_.rtt_ms })
    $visCountryCnt = @{}
    $b3Added = 0
    foreach ($vn in $euVision) {
        if ($b3Added -ge 3 -or $cands.Count -ge $maxCount) { break }
        if ($seenIds.ContainsKey($vn.id)) { continue }
        $cKey = ([string]$vn.country).ToUpperInvariant()
        $cc = if ($visCountryCnt.ContainsKey($cKey)) { [int]$visCountryCnt[$cKey] } else { 0 }
        if ($cc -lt 2) {
            [void]$cands.Add($vn)
            $seenIds[$vn.id] = $true
            $visCountryCnt[$cKey] = $cc + 1
            $b3Added++
        }
    }

    # Bucket 4 (<=1): fastest EU hy2_udp
    $euHy2 = @($activePool | Where-Object {
        $_.network -eq "hy2_udp" -and
        ($euFastCountries -contains ([string]$_.country).ToUpperInvariant())
    } | Sort-Object {
        if ([int]$_.rtt_ms -gt 0) { [int]$_.rtt_ms } else { 65 }
    })
    foreach ($hn in $euHy2) {
        if ($cands.Count -ge $maxCount) { break }
        if (-not $seenIds.ContainsKey($hn.id)) {
            [void]$cands.Add($hn)
            $seenIds[$hn.id] = $true
            break
        }
    }

    # Bucket 5 (<=1): fastest EU Bridge/Relay
    $euBridges = @($activePool | Where-Object {
        [int]$_.rtt_ms -gt 0 -and
        (Test-IsBridgeNode $_) -and
        ($euFastCountries -contains ([string]$_.country).ToUpperInvariant())
    } | Sort-Object { [int]$_.rtt_ms })
    foreach ($bn in $euBridges) {
        if ($cands.Count -ge $maxCount) { break }
        if (-not $seenIds.ContainsKey($bn.id)) {
            [void]$cands.Add($bn)
            $seenIds[$bn.id] = $true
            break
        }
    }

    # Bucket 6: backfill EU reachable -> non-EU reachable -> remaining
    $euReach = @($activePool | Where-Object {
        [int]$_.rtt_ms -gt 0 -and ($euFastCountries -contains ([string]$_.country).ToUpperInvariant())
    } | Sort-Object { [int]$_.rtt_ms })
    foreach ($rn in $euReach) {
        if ($cands.Count -ge $maxCount) { break }
        if (-not $seenIds.ContainsKey($rn.id)) {
            [void]$cands.Add($rn)
            $seenIds[$rn.id] = $true
        }
    }

    $nonEuReach = @($activePool | Where-Object {
        [int]$_.rtt_ms -gt 0 -and ($euFastCountries -notcontains ([string]$_.country).ToUpperInvariant())
    } | Sort-Object { [int]$_.rtt_ms })
    foreach ($rn in $nonEuReach) {
        if ($cands.Count -ge $maxCount) { break }
        if (-not $seenIds.ContainsKey($rn.id)) {
            [void]$cands.Add($rn)
            $seenIds[$rn.id] = $true
        }
    }

    foreach ($fn in $activePool) {
        if ($cands.Count -ge $maxCount) { break }
        if (-not $seenIds.ContainsKey($fn.id)) {
            [void]$cands.Add($fn)
            $seenIds[$fn.id] = $true
        }
    }
    return $cands
}

function Select-WorkingSubAutoProfile([string]$subId, [string]$reason, [string]$excludeNodeId = "") {
    $sub = Get-SubscriptionById $subId
    if ($null -eq $sub -or $null -eq $sub.nodes -or $sub.nodes.Count -eq 0) { return $false }
    $activePool = @(Get-AutoSelectableNodes @($sub.nodes) $excludeNodeId)
    if ($activePool.Count -eq 0) { return $false }

    $null = Test-NodesTcpFast @($activePool) 1300
    $cands = @(Select-DiverseSubCandidates @($activePool) 12)
    if ($cands.Count -eq 0) { return $false }
    $win = Select-FastestProfileParallel @($cands) 7500
    if ($null -eq $win -or $null -eq $win.prof) {
        $seenWave1 = @{}
        foreach ($c in $cands) { $seenWave1[$c.id] = $true }
        $euWave2 = @("NL","DE","FI","SE","PL","EE","LV","LT","CZ","AT","CH","FR","GB","NO","DK","EU")
        $wave2 = @($activePool | Where-Object {
            (-not $seenWave1.ContainsKey($_.id)) -and ([int]$_.rtt_ms -gt 0 -or $_.network -eq "hy2_udp")
        } | Sort-Object {
            $prio = if ([int]$_.rtt_ms -gt 0) { [int]$_.rtt_ms } else { 80 }
            if ($euWave2 -contains ([string]$_.country).ToUpperInvariant()) { $prio -= 120 }
            if (Test-IsBridgeNode $_) { $prio -= 60 }
            $prio
        } | Select-Object -First 10)
        if ($wave2.Count -gt 0) {
            Write-DaemonLog "Subscription auto-select wave 1 had no winner; trying wave 2 ($($wave2.Count) fallback nodes)"
            $win = Select-FastestProfileParallel @($wave2) 7500
        }
    }
    if ($null -ne $win -and $null -ne $win.prof) {
        $script:lastProbeRttMs = [int]$win.rtt
        Clear-ProfilePenalty $win.prof.id
        $script:profileStableSince = Get-Date
        $script:profileStableSinceMono = Get-MonoSec
        $script:state.active_profile = $win.prof.id
        if ($win.prof.host) { $script:vpnServerHost = [string]$win.prof.host }
        Save-State
        Write-DaemonLog "Selected smartest subscription node ($($win.prof.id), $($win.rtt)ms, score=$($win.score)): $reason"
        return $true
    }
    return $false
}

function Select-WorkingAllSubsAutoProfile([string]$reason, [string]$excludeNodeId = "") {
    $allNodes = @(Get-AllSubscriptionNodes)
    if ($allNodes.Count -eq 0) { return $false }
    $activePool = @(Get-AutoSelectableNodes @($allNodes) $excludeNodeId)
    if ($activePool.Count -eq 0) { return $false }

    $null = Test-NodesTcpFast @($activePool) 1300
    $cands = @(Select-DiverseSubCandidates @($activePool) 12)
    if ($cands.Count -eq 0) { return $false }
    $win = Select-FastestProfileParallel @($cands) 7500
    if ($null -eq $win -or $null -eq $win.prof) {
        $seenWave1 = @{}
        foreach ($c in $cands) { $seenWave1[$c.id] = $true }
        $euWave2 = @("NL","DE","FI","SE","PL","EE","LV","LT","CZ","AT","CH","FR","GB","NO","DK","EU")
        $wave2 = @($activePool | Where-Object {
            (-not $seenWave1.ContainsKey($_.id)) -and ([int]$_.rtt_ms -gt 0 -or $_.network -eq "hy2_udp")
        } | Sort-Object {
            $prio = if ([int]$_.rtt_ms -gt 0) { [int]$_.rtt_ms } else { 80 }
            if ($euWave2 -contains ([string]$_.country).ToUpperInvariant()) { $prio -= 120 }
            if (Test-IsBridgeNode $_) { $prio -= 60 }
            $prio
        } | Select-Object -First 10)
        if ($wave2.Count -gt 0) {
            Write-DaemonLog "All-subscriptions auto-select wave 1 had no winner; trying wave 2 ($($wave2.Count) fallback nodes)"
            $win = Select-FastestProfileParallel @($wave2) 7500
        }
    }
    if ($null -ne $win -and $null -ne $win.prof) {
        $script:lastProbeRttMs = [int]$win.rtt
        Clear-ProfilePenalty $win.prof.id
        $script:profileStableSince = Get-Date
        $script:profileStableSinceMono = Get-MonoSec
        $script:state.active_profile = $win.prof.id
        if ($win.prof.host) { $script:vpnServerHost = [string]$win.prof.host }
        Save-State
        Remember-NetworkProfile $win.prof.id
        Write-DaemonLog "Selected smartest subscription node ($($win.prof.id), $($win.rtt)ms, score=$($win.score)): $reason"
        return $true
    }
    return $false
}

function Select-WorkingProfile([string]$reason, [bool]$preferDifferent, [bool]$allowSameFirst = $false, [bool]$ignoreRemembered = $false) {
    if ($ignoreRemembered) {
        $script:profilePenaltyUntil = @{}
        $script:profilePenaltyUntilMono = @{}
        $script:profileFailStreak = @{}
    }
    $allNodes = @(Get-AllSubscriptionNodes)
    if ($allNodes.Count -eq 0) {
        Write-DaemonLog "WARNING: No subscription nodes available ($reason)."
        return $false
    }
    $cur = Get-ActiveProfile
    $curId = if ($cur) { [string]$cur.id } else { "" }
    $pref = [string]$script:state.preferred_profile
    if ($pref -and $pref -ne "auto") {
        if ($pref.StartsWith("sub_auto_")) {
            $subId = $pref.Substring(9)
            $subObjCheck = Get-SubscriptionById $subId
            $exclId = if ($preferDifferent -and $cur -and $cur.sub_id -eq $subId -and $subObjCheck -and $subObjCheck.nodes.Count -gt 1) { $curId } else { "" }
            if (Select-WorkingSubAutoProfile $subId $reason $exclId) {
                return $true
            }
            Write-DaemonLog "WARNING: Subscription auto-select ($subId) found no working node ($reason); falling back to all subscriptions."
        } else {
            $pinned = Get-ProfileById $pref
            if ($null -ne $pinned) {
                if (Test-ProfileLive $pinned) {
                    $script:lastProbeRttMs = $script:lastLiveProbeRttMs
                    if ($script:state.active_profile -ne $pinned.id) {
                        $script:state.active_profile = $pinned.id
                        Save-State
                    }
                    if ($pinned.host) { $script:vpnServerHost = [string]$pinned.host }
                    Write-DaemonLog "Verified pinned VPN node ($($pinned.id)): $reason"
                    return $true
                }
                if ($pinned.sub_id) {
                    if (Select-WorkingSubAutoProfile $pinned.sub_id "failover from $($pinned.id): $reason" $pinned.id) {
                        return $true
                    }
                }
                $fpClock = Get-NetFingerprint
                if ($fpClock.has_net -and (Sync-SystemClockIfSkewed)) {
                    if (Test-ProfileLive $pinned) {
                        $script:lastProbeRttMs = $script:lastLiveProbeRttMs
                        if ($script:state.active_profile -ne $pinned.id) {
                            $script:state.active_profile = $pinned.id
                            Save-State
                        }
                        if ($pinned.host) { $script:vpnServerHost = [string]$pinned.host }
                        Write-DaemonLog "Verified pinned VPN node ($($pinned.id)) after clock sync: $reason"
                        return $true
                    }
                }
                if (Select-WorkingAllSubsAutoProfile "emergency failover from $($pinned.id): $reason" $pinned.id) {
                    return $true
                }
                if ($script:state.active_profile -ne $pinned.id) {
                    $script:state.active_profile = $pinned.id
                    Save-State
                }
                Write-DaemonLog "WARNING: Pinned VPN node ($($pinned.id)) failed probe ($reason) and no emergency fallback succeeded; keeping pinned node."
                return $false
            }
            $script:state.preferred_profile = "auto"
            Save-State
        }
    }

    $exclAuto = if ($preferDifferent -and (-not $allowSameFirst) -and $allNodes.Count -gt 1) { $curId } else { "" }
    if (-not $ignoreRemembered -and -not $preferDifferent) {
        $netKey = Get-CurrentNetworkKey
        if (-not [string]::IsNullOrWhiteSpace($netKey) -and $null -ne $script:state.network_profiles -and $script:state.network_profiles.Contains($netKey)) {
            $memId = [string]$script:state.network_profiles[$netKey]
            $memProf = Get-ProfileById $memId
            $blockedMemCountries = @("RU","BY","CN","IR","KP","AQ")
            $memIsBlocked = ($null -ne $memProf) -and (([bool]$memProf.is_ru) -or ($blockedMemCountries -contains ([string]$memProf.country).ToUpperInvariant()))
            if ($null -ne $memProf -and (-not $memIsBlocked) -and (-not (Test-ProfilePenalized $memProf.id))) {
                Write-DaemonLog "Checking remembered subscription node $($memProf.id) for network $netKey"
                if (Test-ProfileLive $memProf) {
                    Record-ProfileProbeResult $memProf.id $true ([int]$script:lastLiveProbeRttMs) "race" -1
                    if ([int]$script:lastLiveProbeRttMs -le 750) {
                        $script:lastProbeRttMs = $script:lastLiveProbeRttMs
                        Clear-ProfilePenalty $memProf.id
                        $script:profileStableSince = Get-Date
                        $script:profileStableSinceMono = Get-MonoSec
                        if ($memProf.id -ne $curId) {
                            $script:state.active_profile = $memProf.id
                            Save-State
                        }
                        if ($memProf.host) { $script:vpnServerHost = [string]$memProf.host }
                        Remember-NetworkProfile $memProf.id
                        Write-DaemonLog "Verified remembered subscription node ($($memProf.id), $($script:lastLiveProbeRttMs)ms): $reason"
                        return $true
                    }
                    Write-DaemonLog "Remembered node $($memProf.id) is slow ($($script:lastLiveProbeRttMs)ms); racing subscriptions for faster route"
                } else {
                    Mark-ProfileFailed $memProf.id
                    if ($allNodes.Count -gt 1) { $exclAuto = $memProf.id }
                }
            }
        }
    }

    if (Select-WorkingAllSubsAutoProfile $reason $exclAuto) {
        return $true
    }
    if (-not [string]::IsNullOrEmpty($exclAuto)) {
        if (Select-WorkingAllSubsAutoProfile "$reason (retry including $exclAuto)" "") {
            return $true
        }
    }
    Write-DaemonLog "WARNING: No working subscription node found during probe ($reason); keeping $curId"
    return $false
}

function Try-SwitchToFasterProfile([int]$currentRtt) {
    if (-not $script:vpnEnabled) { return $false }
    $pref = [string]$script:state.preferred_profile
    $isSubAuto = ($pref -and $pref.StartsWith("sub_auto_"))
    if ($pref -and $pref -ne "auto" -and (-not $isSubAuto)) { return $false }

    $cur = Get-ActiveProfile
    if ($null -eq $cur) { return $false }
    $pool = @()
    if ($isSubAuto) {
        $subId = $pref.Substring(9)
        $sub = Get-SubscriptionById $subId
        if ($null -eq $sub -or $null -eq $sub.nodes) { return $false }
        $pool = @(Get-AutoSelectableNodes @($sub.nodes) $cur.id)
    } else {
        $allNodes = @(Get-AllSubscriptionNodes)
        $pool = @(Get-AutoSelectableNodes @($allNodes) $cur.id)
    }
    $pool = @($pool | Where-Object { $_.id -ne $cur.id })
    if ($pool.Count -eq 0) { return $false }

    $null = Test-NodesTcpFast @($pool) 1200
    $alts = @(Select-DiverseSubCandidates @($pool) 11)
    if ($alts.Count -eq 0) { return $false }

    $raceCands = New-Object System.Collections.ArrayList
    [void]$raceCands.Add($cur)
    foreach ($a in $alts) {
        if ($raceCands.Count -ge 12) { break }
        if ($a.id -ne $cur.id) { [void]$raceCands.Add($a) }
    }

    $raceOut = Select-FastestProfileParallel @($raceCands) 7500 -ReturnAll
    $results = if ($null -ne $raceOut -and $null -ne $raceOut.results) { $raceOut.results } else { @{} }
    $curRes = if ($results.ContainsKey([string]$cur.id)) { $results[[string]$cur.id] } else { $null }
    $altWins = @($results.Values | Where-Object { $null -ne $_ -and $_.prof.id -ne $cur.id } | Sort-Object @{ Expression = { [int]$_.score } }, @{ Expression = { [int]$_.rtt } })

    if ($altWins.Count -gt 0) {
        $bestAlt = $altWins[0]
        $bestProf = $bestAlt.prof
        $bestRtt = [int]$bestAlt.rtt
        $bestScore = [int]$bestAlt.score
        $shouldSwitch = $false
        if ($null -eq $curRes) {
            $shouldSwitch = $true
        } else {
            $curRaceRtt = [int]$curRes.rtt
            $curRaceScore = [int]$curRes.score
            $rttWin = ($bestRtt -gt 0 -and $bestRtt -le [int][Math]::Round(0.60 * [double]$curRaceRtt) -and (($curRaceRtt - $bestRtt) -ge 250))
            $scoreWin = ($bestScore -gt 0 -and $bestScore -le [int][Math]::Round(0.65 * [double]$curRaceScore) -and (($curRaceScore - $bestScore) -ge 250))
            if ($rttWin -or $scoreWin) { $shouldSwitch = $true }
        }

        if ($shouldSwitch) {
            Clear-ProfilePenalty $bestProf.id
            $script:profileStableSince = Get-Date
            $script:profileStableSinceMono = Get-MonoSec
            $script:state.active_profile = $bestProf.id
            if ($bestProf.host) { $script:vpnServerHost = [string]$bestProf.host }
            Save-State
            Remember-NetworkProfile $bestProf.id
            $curRaceInfo = if ($curRes) { "$($curRes.rtt)ms/score=$($curRes.score)" } else { "failed" }
            Write-DaemonLog "Smart failover (degraded): $($cur.id) (health=${currentRtt}ms, race=${curRaceInfo}) -> $($bestProf.id) (${bestRtt}ms/score=${bestScore})"
            Start-Xray $true | Out-Null
            if ([bool]$script:state.full_vpn) {
                Sync-SingBoxAndNrpt
            } else {
                Flush-SystemDnsCache
            }
            $script:lastProbeRttMs = $bestRtt
            return $true
        }
        $curRaceInfo2 = if ($curRes) { "$($curRes.rtt)ms/score=$($curRes.score)" } else { "failed" }
        Write-DaemonLog "Degraded probe (${currentRtt}ms on $($cur.id)): keeping active node (cur=${curRaceInfo2}, best alt=$($bestProf.id) ${bestRtt}ms/score=${bestScore})"
        return $false
    }

    Write-DaemonLog "Degraded probe (${currentRtt}ms on $($cur.id)): keeping active node (no faster alternative)"
    return $false
}

function Resolve-Ipv4UdpDirect([string]$name, [string]$server, [int]$timeoutMs = 1200) {
    $ips = @()
    if ([string]::IsNullOrWhiteSpace($name) -or [string]::IsNullOrWhiteSpace($server)) { return $ips }
    $udp = $null
    try {
        $txHi = [byte](Get-Random -Minimum 1 -Maximum 255)
        $txLo = [byte](Get-Random -Minimum 1 -Maximum 255)
        $pkt = New-Object System.Collections.Generic.List[byte]
        $pkt.AddRange([byte[]]@($txHi,$txLo, 0x01,0x00, 0x00,0x01, 0x00,0x00, 0x00,0x00, 0x00,0x00))
        foreach ($lbl in $name.Split('.')) {
            if ([string]::IsNullOrEmpty($lbl)) { continue }
            $lb = [System.Text.Encoding]::ASCII.GetBytes($lbl)
            $pkt.Add([byte]$lb.Length)
            $pkt.AddRange($lb)
        }
        $pkt.AddRange([byte[]]@(0x00, 0x00,0x01, 0x00,0x01))
        $udp = New-Object System.Net.Sockets.UdpClient
        $udp.Client.ReceiveTimeout = $timeoutMs
        $udp.Client.SendTimeout = $timeoutMs
        [void]$udp.Send($pkt.ToArray(), $pkt.Count, $server, 53)
        $ep = New-Object System.Net.IPEndPoint([System.Net.IPAddress]::Any, 0)
        $resp = $udp.Receive([ref]$ep)
        if ($resp.Length -lt 12) { return $ips }
        if ($resp[0] -ne $txHi -or $resp[1] -ne $txLo) { return $ips }
        if (($resp[3] -band 0x0F) -ne 0) { return $ips }
        $ancount = ([int]$resp[6] -shl 8) -bor [int]$resp[7]
        $pos = 12
        while ($pos -lt $resp.Length -and $resp[$pos] -ne 0) {
            if (($resp[$pos] -band 0xC0) -eq 0xC0) { $pos += 2; break }
            $pos += [int]$resp[$pos] + 1
        }
        if ($pos -lt $resp.Length -and $resp[$pos] -eq 0) { $pos++ }
        $pos += 4
        for ($i = 0; $i -lt $ancount -and ($pos + 12) -le $resp.Length; $i++) {
            while ($pos -lt $resp.Length) {
                if (($resp[$pos] -band 0xC0) -eq 0xC0) {
                    $pos += 2
                    break
                } elseif ($resp[$pos] -eq 0) {
                    $pos++
                    break
                } else {
                    $pos += [int]$resp[$pos] + 1
                }
            }
            if (($pos + 10) -gt $resp.Length) { break }
            $rtype = ([int]$resp[$pos] -shl 8) -bor [int]$resp[$pos + 1]
            $rdlen = ([int]$resp[$pos + 8] -shl 8) -bor [int]$resp[$pos + 9]
            $pos += 10
            if ($rtype -eq 1 -and $rdlen -eq 4 -and ($pos + 4) -le $resp.Length) {
                $ips += "$($resp[$pos]).$($resp[$pos + 1]).$($resp[$pos + 2]).$($resp[$pos + 3])"
            }
            $pos += $rdlen
        }
    } catch {
    } finally {
        if ($null -ne $udp) { try { $udp.Close() } catch {} }
    }
    return $ips
}

function Prepare-SingBoxRuntimeConfig($plan) {
    Refresh-NetCache -Force
    try {
        $dnsIp = if ($script:cachedLocalDns -match '^\d{1,3}(\.\d{1,3}){3}$' -and ($script:cachedLocalDns -notmatch '^(127\.|172\.20\.0\.)')) { $script:cachedLocalDns } else { "1.1.1.1" }
        $script:activeSingBoxLocalDns = $dnsIp
        $cacheDbPath = Escape-JsonAscii (Join-Path $logDir "sing-box-cache.db")

        if ([bool]$plan.full_vpn) {
            $excludeAddrs = New-Object System.Collections.Generic.List[string]
            foreach ($baseEx in @(
                "127.0.0.0/8",
                "10.0.0.0/8",
                "172.16.0.0/12",
                "192.168.0.0/16",
                "169.254.0.0/16",
                "224.0.0.0/4",
                "255.255.255.255/32",
                "::1/128",
                "fc00::/7",
                "fe80::/10",
                "ff00::/8"
            )) {
                if (-not $excludeAddrs.Contains($baseEx)) { $excludeAddrs.Add($baseEx) }
            }
            if (($dnsIp -match '^\d{1,3}(\.\d{1,3}){3}$') -and ($dnsIp -ne "1.1.1.1")) {
                $dnsCidr = "$dnsIp/32"
                if (-not $excludeAddrs.Contains($dnsCidr)) { $excludeAddrs.Add($dnsCidr) }
            }

            $srvHosts = New-Object System.Collections.Generic.List[string]
            $srvDomains = New-Object System.Collections.Generic.List[string]
            $curProf = $null
            try { $curProf = Get-ActiveProfile } catch {}
            foreach ($candHost in @([string]$script:vpnServerHost, $(if ($curProf -and $curProf.host) { [string]$curProf.host } else { "" }))) {
                $ch = $candHost.Trim('[', ']')
                if (-not [string]::IsNullOrWhiteSpace($ch) -and (-not $srvHosts.Contains($ch))) {
                    $srvHosts.Add($ch)
                }
            }
            foreach ($sh in $srvHosts) {
                [System.Net.IPAddress]$shIp = $null
                if ([System.Net.IPAddress]::TryParse($sh, [ref]$shIp)) {
                    if ($sh -match '^\d{1,3}(\.\d{1,3}){3}$' -and ($sh -notmatch '^(127\.|198\.18\.|172\.20\.0\.)')) {
                        $scidr = "$sh/32"
                        if (-not $excludeAddrs.Contains($scidr)) { $excludeAddrs.Add($scidr) }
                    }
                } else {
                    if (-not $srvDomains.Contains($sh)) { $srvDomains.Add($sh) }
                    $resolvedSrv = @()
                    try { $resolvedSrv = @(Resolve-Ipv4UdpDirect $sh $dnsIp 1500) } catch {}
                    if ($resolvedSrv.Count -eq 0) {
                        try {
                            $resolvedSrv = @([System.Net.Dns]::GetHostAddresses($sh) | Where-Object { $_.AddressFamily -eq [System.Net.Sockets.AddressFamily]::InterNetwork } | ForEach-Object { $_.IPAddressToString })
                        } catch {}
                    }
                    foreach ($rip in $resolvedSrv) {
                        if ($rip -match '^\d{1,3}(\.\d{1,3}){3}$' -and ($rip -notmatch '^(127\.|198\.18\.|172\.20\.0\.)')) {
                            $rcidr = "$rip/32"
                            if (-not $excludeAddrs.Contains($rcidr)) { $excludeAddrs.Add($rcidr) }
                        }
                    }
                }
            }
            $excludeAddrsJson = Format-JsonStringArray $excludeAddrs.ToArray()

            $directDomainsClean = New-Object System.Collections.Generic.List[string]
            if ($script:state.custom_direct_domains) {
                foreach ($cdRaw in @($script:state.custom_direct_domains)) {
                    $cdStr = ([string]$cdRaw).Trim().TrimStart('.').ToLowerInvariant()
                    if (-not [string]::IsNullOrWhiteSpace($cdStr) -and (-not $directDomainsClean.Contains($cdStr))) {
                        $directDomainsClean.Add($cdStr)
                    }
                }
            }

            $fullRouteRules = @(
                '{"process_name":["xray.exe","sing-box.exe","UnityMeshService.exe"],"outbound":"direct"}',
                '{"port":53,"action":"hijack-dns"}',
                '{"ip_is_private":true,"outbound":"direct"}',
                '{"port":[80,443],"action":"sniff"}'
            )
            if ($directDomainsClean.Count -gt 0) {
                $fullRouteRules += ('{{"domain_suffix":{0},"outbound":"direct"}}' -f (Format-JsonStringArray $directDomainsClean.ToArray()))
            }

            $fullDnsRules = @(
                '{"query_type":["AAAA","HTTPS","SVCB"],"action":"predefined","rcode":"NOERROR"}'
            )
            if ($srvDomains.Count -gt 0) {
                $fullDnsRules += ('{{"domain":{0},"server":"dns-local"}}' -f (Format-JsonStringArray $srvDomains.ToArray()))
            }
            if ($directDomainsClean.Count -gt 0) {
                $fullDnsRules += ('{{"domain_suffix":{0},"server":"dns-local"}}' -f (Format-JsonStringArray $directDomainsClean.ToArray()))
            }
            if ([bool]$script:state.bypass_ru) {
                $fullDnsRules += '{"domain_suffix":[".ru",".su",".xn--p1ai"],"server":"dns-local"}'
            }

            $json = '{{"log":{{"level":"warn","timestamp":true}},"experimental":{{"cache_file":{{"enabled":true,"path":"{4}","store_fakeip":false}}}},"dns":{{"servers":[{{"tag":"dns-remote","type":"https","server":"1.1.1.1","server_port":443,"path":"/dns-query","detour":"proxy"}},{{"tag":"dns-local","type":"udp","server":"{0}","server_port":53}}],"rules":[{1}],"final":"dns-remote","independent_cache":true}},"inbounds":[{{"type":"tun","tag":"tun-in","interface_name":"unitymesh-discord","address":["172.20.0.1/30","fdfe:dcba:9876::1/126"],"mtu":1400,"auto_route":true,"strict_route":false,"endpoint_independent_nat":true,"udp_timeout":"5m","route_address":["0.0.0.0/1","128.0.0.0/1","::/1","8000::/1"],"route_exclude_address":{2},"stack":"system"}}],"outbounds":[{{"type":"socks","tag":"proxy","server":"127.0.0.1","server_port":10812}},{{"type":"direct","tag":"direct"}}],"route":{{"auto_detect_interface":true,"default_domain_resolver":"dns-local","final":"proxy","rules":[{3}]}}}}' -f `
                (Escape-JsonAscii $dnsIp),
                ($fullDnsRules -join ","),
                $excludeAddrsJson,
                ($fullRouteRules -join ","),
                $cacheDbPath

            [System.IO.File]::WriteAllText($sbRuntimeCfg, $json, $utf8NoBom)
            Set-AdminOnlyFileAcl $sbRuntimeCfg
            Write-DaemonLog "Prepared sing-box runtime config (mode=full_vpn, dns-local=$dnsIp, excludes=$($excludeAddrs.Count), bypass_ru=$([bool]$script:state.bypass_ru))"
            return $sbRuntimeCfg
        }

        $domJson = Format-JsonStringArray $plan.domains

        $routeAddrs = @("172.20.0.2/32", "198.18.0.0/15")
        if ($plan.discord_on -or $plan.serein_on -or $plan.custom_discord_voice) {
            foreach ($c in $script:discordVoiceCidrs) {
                if ($routeAddrs -notcontains $c) { $routeAddrs += $c }
            }
        }
        if ($plan.telegram_on -or $plan.custom_telegram_cidrs) {
            foreach ($c in $script:telegramCidrs) {
                if ($routeAddrs -notcontains $c) { $routeAddrs += $c }
            }
            foreach ($c6 in $script:telegramIpv6Cidrs) {
                if ($routeAddrs -notcontains $c6) { $routeAddrs += $c6 }
            }
        }
        if ($plan.domains -contains "spotify.com") {
            if ($routeAddrs -notcontains "35.186.224.0/24") { $routeAddrs += "35.186.224.0/24" }
            if ($routeAddrs -notcontains "104.199.64.0/22") { $routeAddrs += "104.199.64.0/22" }
            $spSw = [System.Diagnostics.Stopwatch]::StartNew()
            $freshSp = New-Object System.Collections.Generic.List[string]
            foreach ($spHost in @("ap.spotify.com", "apresolve.spotify.com", "api.spotify.com", "accounts.spotify.com", "login5.spotify.com", "spclient.wg.spotify.com")) {
                $remSp = 2000 - [int]$spSw.ElapsedMilliseconds
                if ($remSp -lt 300) { break }
                $resolved = @(Resolve-Ipv4UdpDirect $spHost $dnsIp ([Math]::Min(1000, $remSp)))
                if ($resolved.Count -eq 0) {
                    if ($spHost -eq "ap.spotify.com") { break }
                    continue
                }
                foreach ($ipStr in $resolved) {
                    $cidr = "$ipStr/32"
                    if ($ipStr -and (Test-SafeExtraCidr $cidr)) {
                        if ($freshSp -notcontains $cidr) { $freshSp.Add($cidr) }
                        if ($routeAddrs -notcontains $cidr) { $routeAddrs += $cidr }
                    }
                }
            }
            if ($freshSp.Count -gt 0) {
                $script:cachedSpotifyIps = $freshSp.ToArray()
            } else {
                foreach ($cachedCidr in @($script:cachedSpotifyIps)) {
                    if ($routeAddrs -notcontains $cachedCidr) { $routeAddrs += $cachedCidr }
                }
            }
        }
        if ($plan.extra_cidrs -and $plan.extra_cidrs.Count -gt 0) {
            foreach ($ecidr in $plan.extra_cidrs) {
                if ((Test-SafeExtraCidr $ecidr) -and ($routeAddrs -notcontains $ecidr)) { $routeAddrs += $ecidr }
            }
        }
        $routeAddrsJson = Format-JsonStringArray $routeAddrs

        $routeRules = @()
        $routeRules += '{"process_name":["xray.exe","sing-box.exe"],"outbound":"direct"}'
        $routeRules += '{"port":53,"action":"hijack-dns"}'
        $routeRules += '{"port":[80,443],"action":"sniff"}'
        if ($plan.cdn_proxy_domains -and $plan.cdn_proxy_domains.Count -gt 0) {
            $routeRules += ('{{"domain_suffix":{0},"outbound":"proxy"}}' -f (Format-JsonStringArray $plan.cdn_proxy_domains))
        }
        if ($plan.custom_domains -and $plan.custom_domains.Count -gt 0) {
            $routeRules += ('{{"domain_suffix":{0},"outbound":"proxy"}}' -f (Format-JsonStringArray $plan.custom_domains))
        }
        if ($plan.procs -and $plan.procs.Count -gt 0) {
            $routeRules += ('{{"process_name":{0},"outbound":"proxy"}}' -f (Format-JsonStringArray $plan.procs))
        }
        if ($plan.discord_on) {
            $routeRules += '{"process_path_regex":["(?i)\\\\Discord(PTB|Canary)?\\\\Update\\.exe$"],"outbound":"proxy"}'
        }

        $dnsRules = @()
        if ($plan.domains.Count -gt 0) {
            $dnsRules += ('{{"domain_suffix":{0},"query_type":["A"],"server":"dns-fakeip"}}' -f $domJson)
            $dnsRules += ('{{"domain_suffix":{0},"query_type":["AAAA","HTTPS","SVCB"],"action":"predefined","rcode":"NOERROR"}}' -f $domJson)
        }
        if ([bool]$script:state.bypass_ru) {
            $dnsRules += '{"domain_suffix":[".ru",".su",".xn--p1ai"],"server":"dns-local"}'
        }

        $cacheDbPath = Escape-JsonAscii (Join-Path $logDir "sing-box-cache.db")
        $json = '{{"log":{{"level":"warn","timestamp":true}},"experimental":{{"cache_file":{{"enabled":true,"path":"{4}","store_fakeip":true}}}},"dns":{{"servers":[{{"tag":"dns-fakeip","type":"fakeip","inet4_range":"198.18.0.0/15"}},{{"tag":"dns-remote","type":"https","server":"1.1.1.1","server_port":443,"path":"/dns-query","detour":"proxy"}},{{"tag":"dns-local","type":"udp","server":"{0}","server_port":53}}],"rules":[{1}],"final":"dns-remote","independent_cache":true}},"inbounds":[{{"type":"tun","tag":"tun-in","interface_name":"unitymesh-discord","address":["172.20.0.1/30","fdfe:dcba:9876::1/126"],"mtu":1400,"auto_route":true,"strict_route":false,"endpoint_independent_nat":true,"udp_timeout":"5m","route_address":{2},"stack":"system"}}],"outbounds":[{{"type":"socks","tag":"proxy","server":"127.0.0.1","server_port":10812}},{{"type":"direct","tag":"direct"}}],"route":{{"auto_detect_interface":true,"default_domain_resolver":"dns-local","final":"direct","rules":[{3}]}}}}' -f `
            (Escape-JsonAscii $dnsIp),
            ($dnsRules -join ","),
            $routeAddrsJson,
            ($routeRules -join ","),
            $cacheDbPath

        [System.IO.File]::WriteAllText($sbRuntimeCfg, $json, $utf8NoBom)
        Set-AdminOnlyFileAcl $sbRuntimeCfg
        Write-DaemonLog "Prepared sing-box runtime config (dns-local=$dnsIp, domains=$($plan.domains.Count), discord=$($plan.discord_on), serein=$($plan.serein_on), telegram=$($plan.telegram_on))"
        return $sbRuntimeCfg
    } catch {
        if ($plan.full_vpn -or (-not [bool]$script:state.bypass_ru)) {
            Write-DaemonLog "ERROR: Failed to build runtime sing-box config (aborting fallback to prevent mode/DNS mismatch): $_"
            return $null
        }
        Write-DaemonLog "WARNING: Failed to build runtime sing-box config, falling back to static sing-box.json: $_"
        return $sbCfg
    }
}

function Stop-ByExactPath([string]$exePath) {
    if ([string]::IsNullOrWhiteSpace($exePath)) { return }
    $stoppedIds = @{}
    $hadUnresolved = $false
    try {
        $procName = [System.IO.Path]::GetFileNameWithoutExtension($exePath)
        if (-not [string]::IsNullOrWhiteSpace($procName)) {
            $procs = [System.Diagnostics.Process]::GetProcessesByName($procName)
            foreach ($pr in $procs) {
                $pPath = ""
                try { $pPath = [string]$pr.MainModule.FileName } catch {
                    try { $pPath = [string]$pr.Path } catch {}
                }
                if ([string]::IsNullOrWhiteSpace($pPath)) {
                    $hadUnresolved = $true
                } elseif ([string]::Equals($pPath, $exePath, [System.StringComparison]::OrdinalIgnoreCase)) {
                    $stoppedIds[[int]$pr.Id] = $true
                    Write-DaemonLog "Stopping process PID=$($pr.Id) ($exePath)"
                    try { $pr.Kill() } catch {}
                    try { [void]$pr.WaitForExit(1000) } catch {}
                }
                try { $pr.Dispose() } catch {}
            }
        }
    } catch {
        $hadUnresolved = $true
    }
    if ($stoppedIds.Count -eq 0 -or $hadUnresolved) {
        try {
            Get-CimInstance Win32_Process -ErrorAction SilentlyContinue | Where-Object {
                $_.ExecutablePath -and [string]::Equals([string]$_.ExecutablePath, $exePath, [System.StringComparison]::OrdinalIgnoreCase) -and (-not $stoppedIds.ContainsKey([int]$_.ProcessId))
            } | ForEach-Object {
                $stoppedIds[[int]$_.ProcessId] = $true
                Write-DaemonLog "Stopping process (WMI fallback) PID=$($_.ProcessId) ($exePath)"
                Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue
            }
        } catch {}
    }
}

function Stop-UnityMeshProcesses {
    if ($script:sbProc) {
        try {
            if (-not $script:sbProc.HasExited) {
                Stop-Process -Id $script:sbProc.Id -Force -ErrorAction SilentlyContinue
            }
        } catch {}
        try { $script:sbProc.Dispose() } catch {}
    }
    if ($script:hy2Proc) {
        try {
            if (-not $script:hy2Proc.HasExited) {
                Stop-Process -Id $script:hy2Proc.Id -Force -ErrorAction SilentlyContinue
            }
        } catch {}
        try { $script:hy2Proc.Dispose() } catch {}
    }
    if ($script:xrayProc) {
        try {
            if (-not $script:xrayProc.HasExited) {
                Stop-Process -Id $script:xrayProc.Id -Force -ErrorAction SilentlyContinue
            }
        } catch {}
        try { $script:xrayProc.Dispose() } catch {}
    }
    Stop-ByExactPath $sbExe
    Stop-ByExactPath $xrayExe
    $script:sbProc = $null
    $script:hy2Proc = $null
    $script:xrayProc = $null
    $script:xrayMode = "stopped"
}

function Test-PortListening([int]$port) {
    $tcp = $null
    $iar = $null
    try {
        $tcp = New-Object System.Net.Sockets.TcpClient
        $iar = $tcp.BeginConnect("127.0.0.1", $port, $null, $null)
        if ($iar.AsyncWaitHandle.WaitOne(150)) {
            $tcp.EndConnect($iar)
            return $true
        }
    } catch {
    } finally {
        if ($null -ne $iar -and $null -ne $iar.AsyncWaitHandle) { try { $iar.AsyncWaitHandle.Close() } catch {} }
        if ($null -ne $tcp) { try { $tcp.Close() } catch {} }
    }
    return $false
}

function Test-SocksListening {
    return ((Test-PortListening 20808) -and (Test-PortListening 20812))
}

function Add-DiscordNrpt([string[]]$domains, [switch]$GlobalRoot) {
    try {
        $existing = Get-DnsClientNrptRule -ErrorAction SilentlyContinue | Where-Object { $_.Comment -eq "UnityMeshDiscord" }
        if ($existing) {
            $existing | Remove-DnsClientNrptRule -Force -ErrorAction SilentlyContinue
        }
        if ($GlobalRoot) {
            Add-DnsClientNrptRule -Namespace @(".") -NameServers "172.20.0.2" -Comment "UnityMeshDiscord" -DisplayName "UnityMeshFullVpn" -ErrorAction Stop | Out-Null
            $script:cachedNrpt = $true
            Write-DaemonLog "NRPT root rule enabled ('.' -> 172.20.0.2)"
            return
        }
        if (-not $domains -or $domains.Count -eq 0) {
            $script:cachedNrpt = $false
            return
        }
        $namespaces = @()
        foreach ($d in $domains) {
            $clean = $d.Trim().TrimStart('.')
            if (-not [string]::IsNullOrWhiteSpace($clean)) {
                $namespaces += $clean
                $namespaces += ".$clean"
            }
        }
        Add-DnsClientNrptRule -Namespace $namespaces -NameServers "172.20.0.2" -Comment "UnityMeshDiscord" -DisplayName "UnityMeshDiscord" -ErrorAction Stop | Out-Null
        $script:cachedNrpt = $true
        Write-DaemonLog "NRPT rules enabled ($($namespaces.Count) namespaces -> 172.20.0.2)"
    } catch {
        Write-DaemonLog "ERROR adding NRPT rules: $_"
    }
}

function Remove-DiscordNrpt {
    try {
        $existing = Get-DnsClientNrptRule -ErrorAction SilentlyContinue | Where-Object { $_.Comment -eq "UnityMeshDiscord" }
        if ($existing) {
            $existing | Remove-DnsClientNrptRule -Force -ErrorAction SilentlyContinue
            Write-DaemonLog "NRPT rules removed."
        }
        $script:cachedNrpt = $false
    } catch {
        Write-DaemonLog "ERROR removing NRPT rules: $_"
    }
}

function Start-Xray([bool]$vpnOn) {
    $mode = if ($vpnOn) { "proxy" } else { "direct" }
    try {
        [UnityMeshHttpProxyShield]::BeginRecovery()
        [UnityMeshAppProxyShield]::BeginRecovery()
    } catch {}
    Sync-AppProxyShieldPorts
    $curProf = Get-ActiveProfile
    if ($vpnOn -and $null -eq $curProf) {
        Write-DaemonLog "WARNING: Aborting Start-Xray because no subscription server is configured."
        $script:xrayMode = "stopped"
        return $null
    }
    if ($vpnOn -and $curProf.network -eq "hy2_udp") {
        $hy2Ok = Start-Hy2Relay $curProf
        if ($null -eq $hy2Ok) {
            Write-DaemonLog "ERROR: Aborting Start-Xray because Hysteria2 relay failed to start."
            $script:xrayMode = "stopped"
            return $null
        }
    } else {
        Stop-Hy2Relay
    }
    $configPath = Prepare-XrayRuntimeConfig $vpnOn
    if ([string]::IsNullOrWhiteSpace($configPath)) {
        Write-DaemonLog "ERROR: Aborting Start-Xray because runtime config could not be prepared (mode=$mode)."
        $script:xrayMode = "stopped"
        Stop-Hy2Relay
        return $null
    }
    if ($script:xrayProc) {
        try {
            if (-not $script:xrayProc.HasExited) {
                Stop-Process -Id $script:xrayProc.Id -Force -ErrorAction SilentlyContinue
                try { [void]$script:xrayProc.WaitForExit(1000) } catch {}
            }
        } catch {}
        try { $script:xrayProc.Dispose() } catch {}
        $script:xrayProc = $null
    }
    Stop-ByExactPath $xrayExe
    $stopDeadlineMono = (Get-MonoSec) + 1.8
    while ((Get-MonoSec) -lt $stopDeadlineMono) {
        if ((-not (Test-PortListening 10894)) -and (-not (Test-PortListening 20808)) -and (-not (Test-PortListening 20812))) { break }
        Start-Sleep -Milliseconds 30
    }

    Rotate-LogFile "$logDir\xray.log" 2097152
    Rotate-LogFile "$logDir\xray.err.log" 2097152

    $p = $null
    try {
        $p = Start-Process -FilePath $xrayExe `
            -ArgumentList @("run", "-c", $configPath) `
            -WorkingDirectory $binDir `
            -WindowStyle Hidden `
            -RedirectStandardOutput "$logDir\xray.log" `
            -RedirectStandardError "$logDir\xray.err.log" `
            -PassThru
    } catch {
        Write-DaemonLog "ERROR: Failed to launch xray.exe: $_"
        $p = $null
    }
    if ($null -eq $p) {
        $script:xrayProc = $null
        $script:xrayMode = "stopped"
        Stop-Hy2Relay
        return $null
    }
    try { $p.PriorityClass = [System.Diagnostics.ProcessPriorityClass]::AboveNormal } catch {}
    $script:xrayProc = $p
    $script:xrayMode = $mode
    $nowMono = Get-MonoSec
    $script:lastXrayStartedAt = Get-Date
    $script:lastXrayStartedMono = $nowMono
    $script:lastHealthProbeAt = (Get-Date).AddSeconds(-($script:healthIntervalSec - 6))
    $script:lastHealthProbeMono = $nowMono - [double]($script:healthIntervalSec - 6)
    $script:profileStableSince = Get-Date
    $script:profileStableSinceMono = $nowMono
    $script:socksDeadStreak = 0
    Write-DaemonLog "Started xray.exe PID=$($p.Id) mode=$mode"

    $deadlineMono = (Get-MonoSec) + 12.0
    while ((Get-MonoSec) -lt $deadlineMono) {
        if ($p.HasExited) {
            Write-DaemonLog "ERROR: xray.exe exited prematurely with code $($p.ExitCode)"
            $script:xrayMode = "stopped"
            try { $p.Dispose() } catch {}
            $script:xrayProc = $null
            Stop-Hy2Relay
            return $null
        }
        if ((Test-PortListening 10894) -and (Test-PortListening 20808) -and (Test-PortListening 20812)) {
            if (-not $p.HasExited) {
                try {
                    [UnityMeshHttpProxyShield]::SetVpnActive($vpnOn)
                    [UnityMeshHttpProxyShield]::SetBackendReady($vpnOn)
                    [UnityMeshAppProxyShield]::SetVpnActive($vpnOn)
                    [UnityMeshAppProxyShield]::SetBackendReady($vpnOn)
                } catch {}
                Write-DaemonLog "xray.exe listening (mode=$mode)"
                return $p
            }
        }
        Start-Sleep -Milliseconds 30
    }
    Write-DaemonLog "WARNING: Timed out waiting for 127.0.0.1:10894/20808/20812; killing hung xray.exe."
    try { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue } catch {}
    try { $p.Dispose() } catch {}
    $script:xrayProc = $null
    $script:xrayMode = "stopped"
    Stop-Hy2Relay
    return $null
}

function Reset-HealthProbe {
    if ($null -ne $script:healthProbeStream) {
        try { $script:healthProbeStream.Close() } catch {}
    }
    if ($null -ne $script:healthProbeResp) {
        try { $script:healthProbeResp.Close() } catch {}
    }
    if ($null -ne $script:healthProbeReq) {
        try { $script:healthProbeReq.Abort() } catch {}
    }
    $script:healthProbeReq = $null
    $script:healthProbeIar = $null
    $script:healthProbeResp = $null
    $script:healthProbeStream = $null
    $script:healthProbeReadIar = $null
    $script:healthProbeBuf = $null
    $script:healthProbeBytes = 0
    $script:healthProbeIsPayload = $false
    $script:healthProbeStartedAt = [DateTime]::MinValue
    $script:healthProbeStartedMono = 0.0
}

function Test-TcpPortFast([string]$targetHost, [int]$targetPort) {
    if ([string]::IsNullOrWhiteSpace($targetHost) -or $targetPort -le 0) { return $false }
    $tcp = $null
    $iar = $null
    try {
        $hClean = $targetHost.Trim('[', ']')
        [System.Net.IPAddress]$ipParsed = $null
        if ([System.Net.IPAddress]::TryParse($hClean, [ref]$ipParsed)) {
            $tcp = New-Object System.Net.Sockets.TcpClient($ipParsed.AddressFamily)
            $iar = $tcp.BeginConnect($ipParsed, $targetPort, $null, $null)
        } else {
            try {
                $tcp = New-Object System.Net.Sockets.TcpClient([System.Net.Sockets.AddressFamily]::InterNetworkV6)
                $tcp.Client.DualMode = $true
            } catch {
                if ($null -ne $tcp) { try { $tcp.Close() } catch {} }
                $tcp = New-Object System.Net.Sockets.TcpClient
            }
            $iar = $tcp.BeginConnect($hClean, $targetPort, $null, $null)
        }
        if ($iar.AsyncWaitHandle.WaitOne(1000)) {
            $tcp.EndConnect($iar)
            return $true
        }
    } catch {
    } finally {
        if ($null -ne $iar) { try { $iar.AsyncWaitHandle.Close() } catch {} }
        if ($null -ne $tcp) { try { $tcp.Close() } catch {} }
    }
    return $false
}

function Test-VpnServerReachable {
    $targets = New-Object System.Collections.ArrayList
    $seenTargets = @{}
    $addTarget = {
        param([string]$h, [int]$p)
        if ([string]::IsNullOrWhiteSpace($h) -or $p -le 0) { return }
        $hc = $h.Trim('[', ']')
        $k = $hc + ":" + $p
        if (-not $seenTargets.ContainsKey($k)) {
            $seenTargets[$k] = $true
            [void]$targets.Add(@{ h = $hc; p = $p })
        }
    }

    & $addTarget $script:vpnServerHost ([int]$script:vpnServerPort)
    $actProf = Get-ActiveProfile
    if ($null -ne $actProf -and $actProf.host) {
        & $addTarget ([string]$actProf.host) ([int]$actProf.port)
    }
    & $addTarget "1.1.1.1" 443
    & $addTarget "8.8.8.8" 443
    if ([bool]$script:state.full_vpn -and ($script:cachedLocalDns -match '^\d{1,3}(\.\d{1,3}){3}$') -and ($script:cachedLocalDns -ne "1.1.1.1") -and ($script:cachedLocalDns -notmatch '^(127\.|172\.20\.0\.)')) {
        & $addTarget $script:cachedLocalDns 53
    }

    $slots = New-Object System.Collections.ArrayList
    $ok = $false
    try {
        foreach ($tgt in $targets) {
            $tcp = $null
            try {
                [System.Net.IPAddress]$ipParsed = $null
                if ([System.Net.IPAddress]::TryParse([string]$tgt.h, [ref]$ipParsed)) {
                    $tcp = New-Object System.Net.Sockets.TcpClient($ipParsed.AddressFamily)
                    $iar = $tcp.BeginConnect($ipParsed, [int]$tgt.p, $null, $null)
                } else {
                    try {
                        $tcp = New-Object System.Net.Sockets.TcpClient([System.Net.Sockets.AddressFamily]::InterNetworkV6)
                        $tcp.Client.DualMode = $true
                    } catch {
                        if ($null -ne $tcp) { try { $tcp.Close() } catch {} }
                        $tcp = New-Object System.Net.Sockets.TcpClient
                    }
                    $iar = $tcp.BeginConnect([string]$tgt.h, [int]$tgt.p, $null, $null)
                }
                [void]$slots.Add(@{ tcp = $tcp; iar = $iar; done = $false })
            } catch {
                if ($null -ne $tcp) { try { $tcp.Close() } catch {} }
            }
        }
        if ($slots.Count -eq 0) { return $false }

        $deadlineMono = (Get-MonoSec) + 1.5
        while ((Get-MonoSec) -lt $deadlineMono) {
            $pending = 0
            foreach ($s in $slots) {
                if ($s.done) { continue }
                if ($s.iar.IsCompleted) {
                    $s.done = $true
                    try {
                        $s.tcp.EndConnect($s.iar)
                        $ok = $true
                        break
                    } catch {}
                } else {
                    $pending++
                }
            }
            if ($ok -or $pending -eq 0) { break }
            Start-Sleep -Milliseconds 25
        }
    } finally {
        foreach ($s in $slots) {
            try { $s.iar.AsyncWaitHandle.Close() } catch {}
            try { $s.tcp.Close() } catch {}
        }
    }
    return $ok
}

function Test-ActiveTunnelFast {
    foreach ($url in @("http://www.gstatic.com/generate_204", "http://cp.cloudflare.com/generate_204")) {
        try {
            $req = [System.Net.HttpWebRequest]::Create($url)
            $req.Method = "GET"
            $req.Proxy = New-Object System.Net.WebProxy("http://127.0.0.1:10894")
            $req.KeepAlive = $false
            $req.AllowAutoRedirect = $false
            $req.Timeout = 3500
            $req.ReadWriteTimeout = 3500
            $sw = [System.Diagnostics.Stopwatch]::StartNew()
            $resp = $req.GetResponse()
            $sw.Stop()
            if ($null -ne $resp) { $resp.Close() }
            $script:lastProbeRttMs = [int][Math]::Max(1, $sw.ElapsedMilliseconds)
            return $true
        } catch {
            try {
                $ex = $_.Exception
                if ($null -ne $ex -and $ex -is [System.Net.WebException] -and $null -ne $ex.Response) { $ex.Response.Close() }
                elseif ($null -ne $ex -and $null -ne $ex.InnerException -and $ex.InnerException -is [System.Net.WebException] -and $null -ne $ex.InnerException.Response) { $ex.InnerException.Response.Close() }
            } catch {}
        }
    }
    return $false
}

function Start-HealthProbe {
    Reset-HealthProbe
    try {
        $script:healthProbeCounter++
        $isPayload = ((($script:healthProbeCounter % 10) -eq 0) -or $script:lastHealthProbeFailedPayload)
        $script:healthProbeIsPayload = $isPayload
        $script:healthProbeBytes = 0
        if ($isPayload) {
            $url = $script:probe36kPrimaryUrl
            $toMs = 6000
        } else {
            $script:healthProbeToggle = -not $script:healthProbeToggle
            $url = if ($script:healthProbeToggle) { "http://cp.cloudflare.com/generate_204" } else { "http://www.gstatic.com/generate_204" }
            $toMs = $script:healthProbeTimeoutMs
        }
        $req = [System.Net.HttpWebRequest]::Create($url)
        $req.Method = "GET"
        $req.Proxy = New-Object System.Net.WebProxy("http://127.0.0.1:10894")
        $req.KeepAlive = $false
        $req.AllowAutoRedirect = $false
        $req.Timeout = $toMs
        $req.ReadWriteTimeout = $toMs
        $script:healthProbeReq = $req
        $script:healthProbeStartedAt = Get-Date
        $script:healthProbeStartedMono = Get-MonoSec
        $script:healthProbeIar = $req.BeginGetResponse($null, $null)
    } catch {
        Reset-HealthProbe
    }
}

function Step-HealthProbe {
    if ($null -eq $script:healthProbeReq) { return }
    if ($null -eq $script:healthProbeIar -and $null -eq $script:healthProbeReadIar) { return }
    $done = $false
    $ok = $false
    $maxWaitSec = if ($script:healthProbeIsPayload) { 6.0 } else { 4.0 }
    if ($null -ne $script:healthProbeIar -and $script:healthProbeIar.IsCompleted) {
        try {
            $resp = $script:healthProbeReq.EndGetResponse($script:healthProbeIar)
            $script:healthProbeIar = $null
            if ($script:healthProbeIsPayload -and $null -ne $resp) {
                $script:healthProbeResp = $resp
                $script:healthProbeStream = $resp.GetResponseStream()
                $script:healthProbeBuf = New-Object byte[] 16384
                $script:healthProbeReadIar = $script:healthProbeStream.BeginRead($script:healthProbeBuf, 0, $script:healthProbeBuf.Length, $null, $null)
            } else {
                $done = $true
                if ($null -ne $resp) { $resp.Close() }
                $ok = $true
            }
        } catch {
            try {
                $ex = $_.Exception
                if ($null -ne $ex -and $ex -is [System.Net.WebException] -and $null -ne $ex.Response) { $ex.Response.Close() }
                elseif ($null -ne $ex -and $null -ne $ex.InnerException -and $ex.InnerException -is [System.Net.WebException] -and $null -ne $ex.InnerException.Response) { $ex.InnerException.Response.Close() }
            } catch {}
            $done = $true
            $ok = $false
        }
    } elseif ($null -ne $script:healthProbeReadIar -and $script:healthProbeReadIar.IsCompleted) {
        try {
            $n = $script:healthProbeStream.EndRead($script:healthProbeReadIar)
            $script:healthProbeReadIar = $null
            if ($n -gt 0) {
                $script:healthProbeBytes += $n
            }
            if ($script:healthProbeBytes -ge $script:probe36kMinBytes) {
                $done = $true
                $ok = $true
            } elseif ($n -le 0) {
                $done = $true
                $ok = $false
            } else {
                $script:healthProbeReadIar = $script:healthProbeStream.BeginRead($script:healthProbeBuf, 0, $script:healthProbeBuf.Length, $null, $null)
            }
        } catch {
            $done = $true
            $ok = $false
        }
    } elseif ($script:healthProbeStartedMono -gt 0 -and (((Get-MonoSec) - $script:healthProbeStartedMono) -ge $maxWaitSec)) {
        $done = $true
        $ok = $false
        try { $script:healthProbeReq.Abort() } catch {}
    }

    if (-not $done) { return }
    $nowMono = Get-MonoSec
    $probeMs = if ($script:healthProbeStartedMono -gt 0) {
        [int][Math]::Max(1, [Math]::Round(($nowMono - $script:healthProbeStartedMono) * 1000.0))
    } else {
        -1
    }
    $wasPayload = $script:healthProbeIsPayload
    Reset-HealthProbe

    if ($ok) {
        $script:healthFailCount = 0
        $script:failoverStreak = 0
        $script:lastHealthProbeFailedPayload = $false
        if ((-not $wasPayload) -or $script:lastProbeRttMs -le 0) {
            $script:lastProbeRttMs = $probeMs
        }
        if ($script:profileStableSinceMono -le 0) {
            $script:profileStableSince = Get-Date
            $script:profileStableSinceMono = $nowMono
        }
        $curProfObj = Get-ActiveProfile
        if ($null -ne $curProfObj) {
            Record-ProfileProbeResult $curProfObj.id $true $probeMs "health" -1
            if (($nowMono - $script:profileStableSinceMono) -ge 90.0 -and $probeMs -lt 900) {
                Clear-ProfilePenalty $curProfObj.id
            }
        }
        $prefMode = [string]$script:state.preferred_profile
        $isAutoMode = ($prefMode -eq "" -or $prefMode -eq "auto" -or $prefMode.StartsWith("sub_auto_"))
        $isDegradedHit = (((-not $wasPayload) -and $probeMs -ge $script:degradeRttThresholdMs) -or ($wasPayload -and $probeMs -ge $script:degradePayloadThresholdMs))
        if ($isAutoMode -and $isDegradedHit) {
            if ($script:lastLoopWallJumpSec -ge 3.0) {
                Write-DaemonLog "Health probe high latency (${probeMs}ms) ignored due to loop wall jump ($([Math]::Round($script:lastLoopWallJumpSec, 1))s)"
            } else {
                $script:highRttStreak++
                if ($script:highRttStreak -ge $script:degradeStreakRequired -and (($nowMono - $script:lastDegradeSwitchMono) -ge [double]$script:degradeCooldownSec)) {
                    $script:highRttStreak = 0
                    $script:lastDegradeSwitchAt = Get-Date
                    $script:lastDegradeSwitchMono = $nowMono
                    $null = Try-SwitchToFasterProfile $probeMs
                } elseif ($script:highRttStreak -lt $script:degradeStreakRequired) {
                    $script:lastHealthProbeAt = (Get-Date).AddSeconds(-($script:healthIntervalSec - 4))
                    $script:lastHealthProbeMono = $nowMono - [double]($script:healthIntervalSec - 4)
                }
            }
        } else {
            $script:highRttStreak = 0
        }
        return
    }
    if ($wasPayload) {
        $script:lastHealthProbeFailedPayload = $true
        Write-DaemonLog "WARNING: 36KB payload health check failed (possible TSPU cutoff)"
    } else {
        $script:lastHealthProbeFailedPayload = $false
    }

    $script:healthFailCount++
    if ($script:healthFailCount -eq 1) {
        $script:lastHealthProbeAt = (Get-Date).AddSeconds(-($script:healthIntervalSec - $script:healthRetryIntervalSec))
        $script:lastHealthProbeMono = $nowMono - [double]($script:healthIntervalSec - $script:healthRetryIntervalSec)
        return
    }

    if ($script:healthFailCount -ge 2) {
        $script:lastProbeRttMs = -1
        $script:lastHealthProbeFailedPayload = $false
        $cooldownSec = if ($script:failoverStreak -eq 0) { 6 } elseif ($script:failoverStreak -eq 1) { 10 } elseif ($script:failoverStreak -eq 2) { 20 } else { 30 }
        if (($nowMono - $script:lastXrayStartedMono) -lt [double]$cooldownSec) {
            $script:lastHealthProbeAt = (Get-Date).AddSeconds(-($script:healthIntervalSec - 2))
            $script:lastHealthProbeMono = $nowMono - [double]($script:healthIntervalSec - 2)
            return
        }
        if (Test-VpnServerReachable) {
            $failedProf = Get-ActiveProfile
            if ($null -ne $failedProf) {
                Mark-ProfileFailed $failedProf.id
            }
            $found = Select-WorkingProfile "health probe failed $($script:healthFailCount)x (streak=$($script:failoverStreak))" $true $false
            $script:healthFailCount = 0
            if ($found) {
                $script:failoverStreak = 0
                Start-Xray $true | Out-Null
                if ([bool]$script:state.full_vpn) {
                    Sync-SingBoxAndNrpt
                } else {
                    Flush-SystemDnsCache
                }
            } else {
                $script:failoverStreak++
                $nextRetrySec = [Math]::Min(30, 8 * $script:failoverStreak)
                $script:lastHealthProbeAt = (Get-Date).AddSeconds(-($script:healthIntervalSec - $nextRetrySec))
                $script:lastHealthProbeMono = $nowMono - [double]($script:healthIntervalSec - $nextRetrySec)
            }
        } else {
            Write-DaemonLog "Health probe failed $($script:healthFailCount)x and VPN server is unreachable (Wi-Fi offline); waiting for network."
            $script:healthFailCount = 0
        }
    }
}

function Enforce-DiscordTunClean {
    $isFull = [bool]$script:state.full_vpn
    $iface = Get-NetIPInterface -InterfaceAlias "unitymesh-discord" -AddressFamily IPv4 -ErrorAction SilentlyContinue
    if ($iface) {
        $dns = Get-DnsClientServerAddress -InterfaceAlias "unitymesh-discord" -AddressFamily IPv4 -ErrorAction SilentlyContinue
        $hasDns = ($null -ne $dns -and $null -ne $dns.ServerAddresses -and $dns.ServerAddresses.Count -gt 0)
        if ($isFull) {
            if ($iface.InterfaceMetric -ne 5) {
                Set-NetIPInterface -InterfaceAlias "unitymesh-discord" -AddressFamily IPv4 -InterfaceMetric 5 -ErrorAction SilentlyContinue
            }
            $hasFullDns = ($hasDns -and ($dns.ServerAddresses -contains "172.20.0.2") -and $dns.ServerAddresses.Count -eq 1)
            if (-not $hasFullDns) {
                Set-DnsClientServerAddress -InterfaceAlias "unitymesh-discord" -ServerAddresses "172.20.0.2" -ErrorAction SilentlyContinue
            }
        } else {
            if ($iface.InterfaceMetric -ne 500) {
                Set-NetIPInterface -InterfaceAlias "unitymesh-discord" -AddressFamily IPv4 -InterfaceMetric 500 -ErrorAction SilentlyContinue
            }
            if ($hasDns) {
                Set-DnsClientServerAddress -InterfaceAlias "unitymesh-discord" -ResetServerAddresses -ErrorAction SilentlyContinue
            }
        }
    }
    $iface6 = Get-NetIPInterface -InterfaceAlias "unitymesh-discord" -AddressFamily IPv6 -ErrorAction SilentlyContinue
    if ($iface6) {
        $dns6 = Get-DnsClientServerAddress -InterfaceAlias "unitymesh-discord" -AddressFamily IPv6 -ErrorAction SilentlyContinue
        $hasDns6 = ($null -ne $dns6 -and $null -ne $dns6.ServerAddresses -and $dns6.ServerAddresses.Count -gt 0)
        $targetMet6 = if ($isFull) { 5 } else { 500 }
        if ($iface6.InterfaceMetric -ne $targetMet6) {
            Set-NetIPInterface -InterfaceAlias "unitymesh-discord" -AddressFamily IPv6 -InterfaceMetric $targetMet6 -ErrorAction SilentlyContinue
        }
        if ($hasDns6) {
            Set-DnsClientServerAddress -InterfaceAlias "unitymesh-discord" -ResetServerAddresses -ErrorAction SilentlyContinue
        }
    }
}

function Configure-DiscordTun {
    $isFull = [bool]$script:state.full_vpn
    $deadlineMono = (Get-MonoSec) + 15.0
    $configured = $false
    while ((Get-MonoSec) -lt $deadlineMono) {
        if ($null -eq $script:sbProc -or $script:sbProc.HasExited) {
            $ec = if ($script:sbProc) { $script:sbProc.ExitCode } else { "null" }
            Write-DaemonLog "WARNING: sing-box.exe exited (code=$ec) while waiting for unitymesh-discord."
            return $false
        }
        $iface = Get-NetIPInterface -InterfaceAlias "unitymesh-discord" -AddressFamily IPv4 -ErrorAction SilentlyContinue
        if ($iface) {
            if ($isFull) {
                Set-NetIPInterface -InterfaceAlias "unitymesh-discord" -AddressFamily IPv4 -InterfaceMetric 5 -ErrorAction SilentlyContinue
                Set-NetIPInterface -InterfaceAlias "unitymesh-discord" -AddressFamily IPv6 -InterfaceMetric 5 -ErrorAction SilentlyContinue
                Set-DnsClientServerAddress -InterfaceAlias "unitymesh-discord" -ServerAddresses "172.20.0.2" -ErrorAction SilentlyContinue
            } else {
                Set-NetIPInterface -InterfaceAlias "unitymesh-discord" -AddressFamily IPv4 -InterfaceMetric 500 -ErrorAction SilentlyContinue
                Set-NetIPInterface -InterfaceAlias "unitymesh-discord" -AddressFamily IPv6 -InterfaceMetric 500 -ErrorAction SilentlyContinue
                Set-DnsClientServerAddress -InterfaceAlias "unitymesh-discord" -ResetServerAddresses -ErrorAction SilentlyContinue
            }
            $configured = $true
            break
        }
        Start-Sleep -Milliseconds 50
    }
    if ($configured) {
        Start-Sleep -Milliseconds 150
        Enforce-DiscordTunClean
        Start-Sleep -Milliseconds 250
        Enforce-DiscordTunClean
        $checkIf = Get-NetIPInterface -InterfaceAlias "unitymesh-discord" -AddressFamily IPv4 -ErrorAction SilentlyContinue
        $checkDns = Get-DnsClientServerAddress -InterfaceAlias "unitymesh-discord" -AddressFamily IPv4 -ErrorAction SilentlyContinue
        $dnsList = if ($checkDns -and $checkDns.ServerAddresses) { $checkDns.ServerAddresses -join "," } else { "(none)" }
        Write-DaemonLog "Configured unitymesh-discord: Metric=$($checkIf.InterfaceMetric), DNS=$dnsList"
        return $true
    } else {
        Write-DaemonLog "WARNING: unitymesh-discord interface did not appear within 15s"
        return $false
    }
}

function Start-SingBox($plan) {
    Stop-SingBox
    Rotate-LogFile "$logDir\sing-box.log" 2097152
    Rotate-LogFile "$logDir\sing-box.err.log" 2097152
    $cfgToUse = Prepare-SingBoxRuntimeConfig $plan
    if ([string]::IsNullOrWhiteSpace($cfgToUse)) {
        return $false
    }
    $p = $null
    try {
        $p = Start-Process -FilePath $sbExe `
            -ArgumentList @("run", "-c", $cfgToUse) `
            -WorkingDirectory $binDir `
            -WindowStyle Hidden `
            -RedirectStandardOutput "$logDir\sing-box.log" `
            -RedirectStandardError "$logDir\sing-box.err.log" `
            -PassThru
    } catch {
        Write-DaemonLog "ERROR: Failed to launch sing-box.exe: $_"
        $p = $null
    }
    if ($null -eq $p) {
        return $false
    }
    try { $p.PriorityClass = [System.Diagnostics.ProcessPriorityClass]::AboveNormal } catch {}
    $script:sbProc = $p
    Write-DaemonLog "Started sing-box.exe PID=$($p.Id)"
    $tunOk = Configure-DiscordTun
    Refresh-NetCache -Force
    if (-not $tunOk -or $null -eq $script:sbProc -or $script:sbProc.HasExited) {
        Write-DaemonLog "ERROR: sing-box.exe failed to bring up unitymesh-discord; cleaning up."
        Stop-SingBox
        return $false
    }
    $script:sbFailStreak = 0
    $script:sbNextRetryMono = 0.0
    $script:lastTunCleanMono = Get-MonoSec
    return $true
}

function Stop-SingBox {
    if ($script:sbProc) {
        try {
            if (-not $script:sbProc.HasExited) {
                Write-DaemonLog "Stopping sing-box.exe PID=$($script:sbProc.Id)"
                Stop-Process -Id $script:sbProc.Id -Force -ErrorAction SilentlyContinue
                try { $script:sbProc.WaitForExit(3000) | Out-Null } catch {}
            }
        } catch {}
        try { $script:sbProc.Dispose() } catch {}
    }
    try {
        Get-CimInstance Win32_Process -ErrorAction SilentlyContinue | Where-Object {
            $_.ExecutablePath -eq $sbExe -and $_.CommandLine -and ($_.CommandLine -match 'sing-box(\.runtime)?\.json')
        } | ForEach-Object {
            Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue
        }
    } catch {}
    $script:sbProc = $null
    $deadlineMono = (Get-MonoSec) + 3.0
    while ((Get-MonoSec) -lt $deadlineMono) {
        $iface = Get-NetIPInterface -InterfaceAlias "unitymesh-discord" -AddressFamily IPv4 -ErrorAction SilentlyContinue
        if (-not $iface) { break }
        Start-Sleep -Milliseconds 100
    }
    $script:cachedTunUp = $false
    $script:cachedTunMet = 0
}

function Sync-SingBoxAndNrpt {
    if (-not $script:vpnEnabled) {
        Stop-SingBox
        Remove-DiscordNrpt
        return
    }
    $null = Get-ExternalNrptNamespaces -Force
    $plan = Get-ActiveTunPlan
    if ($plan.need_singbox) {
        $sbStarted = Start-SingBox $plan
        if ($sbStarted) {
            if ($plan.full_vpn) {
                Add-DiscordNrpt @() -GlobalRoot
            } else {
                Add-DiscordNrpt $plan.domains
            }
        } else {
            Remove-DiscordNrpt
        }
    } else {
        Stop-SingBox
        Remove-DiscordNrpt
    }
    ipconfig /flushdns | Out-Null
    Refresh-NetCache -Force
}

function Stop-Xray {
    try {
        [UnityMeshHttpProxyShield]::BeginRecovery()
        if ([UnityMeshAppProxyShield]::IsVpnActive) {
            [UnityMeshAppProxyShield]::BeginRecovery()
        }
    } catch {}
    if ($script:xrayProc) {
        try {
            if (-not $script:xrayProc.HasExited) {
                Write-DaemonLog "Stopping xray.exe PID=$($script:xrayProc.Id)"
                Stop-Process -Id $script:xrayProc.Id -Force -ErrorAction SilentlyContinue
                try { [void]$script:xrayProc.WaitForExit(1500) } catch {}
            }
        } catch {}
        try { $script:xrayProc.Dispose() } catch {}
    }
    Stop-ByExactPath $xrayExe
    Stop-Hy2Relay
    $script:xrayProc = $null
    $script:xrayMode = "stopped"
    $deadlineMono = (Get-MonoSec) + 1.5
    while ((Get-MonoSec) -lt $deadlineMono) {
        if ((-not (Test-PortListening 10894)) -and (-not (Test-PortListening 20808)) -and (-not (Test-PortListening 20812))) { break }
        Start-Sleep -Milliseconds 30
    }
}

function Enable-Vpn {
    $script:vpnStarting = $true
    try {
        $allSubNodes = @(Get-AllSubscriptionNodes)
        if ($allSubNodes.Count -eq 0) {
            Write-DaemonLog "WARNING: Enable-Vpn skipped because no subscription servers are configured."
            $script:vpnEnabled = $false
            try {
                [UnityMeshHttpProxyShield]::SetVpnActive($false)
                [UnityMeshAppProxyShield]::SetVpnActive($false)
            } catch {}
            return
        }
        Sync-AppProxyShieldPorts
        try {
            [UnityMeshHttpProxyShield]::SetVpnActive($true)
            [UnityMeshHttpProxyShield]::BeginRecovery()
            [UnityMeshAppProxyShield]::SetVpnActive($true)
            [UnityMeshAppProxyShield]::BeginRecovery()
        } catch {}
        Reset-HealthProbe
        $script:healthFailCount = 0
        $script:failoverStreak = 0
        $script:highRttStreak = 0
        $script:sbFailStreak = 0
        $script:sbNextRetryMono = 0.0
        $script:wakeRecoveryPending = $false
        $null = Get-ExternalNrptNamespaces -Force
        $plan = Get-ActiveTunPlan
        Write-DaemonLog "Enable-Vpn requested (discord=$($plan.discord_on), full_vpn=$($plan.full_vpn), domains=$($plan.domains.Count))"
        Drain-PendingStatusRequests
        if ($script:daemonShutdownRequested) { return }
        Clear-AllProfilePenalties
        $null = Select-WorkingProfile "vpn enable" $false
        Drain-PendingStatusRequests
        if ($script:daemonShutdownRequested) { return }
        $xrProc = Start-Xray $true
        if ($null -eq $xrProc) {
            Write-DaemonLog "ERROR: Enable-Vpn failed to start xray.exe; aborting."
            $script:vpnEnabled = $false
            try {
                [UnityMeshHttpProxyShield]::SetVpnActive($false)
                [UnityMeshAppProxyShield]::SetVpnActive($false)
            } catch {}
            return
        }
        Drain-PendingStatusRequests
        if ($script:daemonShutdownRequested) { return }
        if ($plan.need_singbox) {
            $sbStarted = Start-SingBox $plan
            if ($sbStarted) {
                if ($plan.full_vpn) {
                    Add-DiscordNrpt @() -GlobalRoot
                } else {
                    Add-DiscordNrpt $plan.domains
                }
            } else {
                Remove-DiscordNrpt
            }
        } else {
            Stop-SingBox
            Remove-DiscordNrpt
        }
        Drain-PendingStatusRequests
        if ($script:daemonShutdownRequested) { return }
        Apply-AllEnabledProxyHooks
        Flush-SystemDnsCache
        $script:vpnEnabled = $true
        $script:connectedAt = Get-Date
        Refresh-NetCache -Force
        $fp = Get-NetFingerprint
        $script:lastHasNet = $fp.has_net
        $script:lastNetFingerprint = $fp.fingerprint
        Write-DaemonLog "Enable-Vpn complete."
    } finally {
        $script:vpnStarting = $false
    }
}

function Disable-Vpn([switch]$CleanupHooks) {
    Write-DaemonLog "Disable-Vpn requested (cleanupHooks=$CleanupHooks)"
    $script:vpnEnabled = $false
    $script:vpnStarting = $false
    $script:wakeRecoveryPending = $false
    $script:connectedAt = $null
    $script:lastProbeRttMs = -1
    try {
        [UnityMeshHttpProxyShield]::SetVpnActive($false)
        [UnityMeshAppProxyShield]::SetVpnActive($false)
    } catch {}
    Reset-HealthProbe
    $script:healthFailCount = 0
    $script:failoverStreak = 0
    $script:highRttStreak = 0
    Stop-SingBox
    Stop-Xray
    Remove-DiscordNrpt
    if ($CleanupHooks) {
        Suspend-AllProxyHooks
    } else {
        Sync-AppProxyShieldPorts
    }
    Flush-SystemDnsCache
    Refresh-NetCache -Force
    $remSb = @([System.Diagnostics.Process]::GetProcessesByName("sing-box"))
    $remXr = @([System.Diagnostics.Process]::GetProcessesByName("xray"))
    foreach ($rx in $remXr) { try { $rx.Dispose() } catch {} }
    foreach ($rs in $remSb) { try { $rs.Dispose() } catch {} }
    Write-DaemonLog "Disable-Vpn complete (remaining sing-box=$($remSb.Count), xray=$($remXr.Count))."
}

$script:wakeRecoveryPending     = $false
$script:wakeRecoveryReason      = ""
$script:wakeRecoveryStartedAt   = [DateTime]::MinValue
$script:wakeRecoveryStartedMono = 0.0
$script:wakeRecoveryDeadlineMono = 0.0
$script:wakeRecoveryLastCheckMono = -10000.0

function Step-WakeRecovery {
    if (-not $script:wakeRecoveryPending) { return }
    if (-not $script:vpnEnabled) {
        $script:wakeRecoveryPending = $false
        return
    }
    $nowMono = Get-MonoSec
    if (($nowMono - $script:wakeRecoveryLastCheckMono) -lt 0.25) {
        return
    }
    $script:wakeRecoveryLastCheckMono = $nowMono

    $wakeFp = Get-NetFingerprint
    if ($wakeFp.has_net -and (Test-VpnServerReachable)) {
        $fpChanged = ($wakeFp.fingerprint -ne $script:lastNetFingerprint)
        $script:wakeRecoveryPending = $false
        $script:lastHasNet = $wakeFp.has_net
        $script:lastNetFingerprint = $wakeFp.fingerprint
        Refresh-NetCache -Force
        try {
            [UnityMeshHttpProxyShield]::BeginRecovery()
            [UnityMeshAppProxyShield]::BeginRecovery()
        } catch {}
        if ($fpChanged) {
            $null = Select-WorkingProfile "wake network changed" $false
        }
        $plan = Get-ActiveTunPlan
        $actProf = Get-ActiveProfile
        Start-Xray $true | Out-Null
        $script:lastHealthProbeAt = (Get-Date).AddSeconds(-($script:healthIntervalSec - 3))
        $script:lastHealthProbeMono = (Get-MonoSec) - [double]($script:healthIntervalSec - 3)
        if ($plan.need_singbox) {
            if ($plan.full_vpn -or -not $script:cachedTunUp -or $null -eq $script:sbProc -or $script:sbProc.HasExited -or ($script:cachedLocalDns -and $script:cachedLocalDns -ne $script:activeSingBoxLocalDns)) {
                Sync-SingBoxAndNrpt
            } else {
                Enforce-DiscordTunClean
                Flush-SystemDnsCache
            }
        } else {
            Flush-SystemDnsCache
        }
        $actProfLabel = if ($actProf) { [string]$actProf.id } else { "none" }
        try { [UnityMeshNetWatcher]::ConsumeWake() | Out-Null } catch {}
        try { [UnityMeshNetWatcher]::ConsumeNetChange(0) | Out-Null } catch {}
        $elMs = [int][Math]::Max(1, [Math]::Round(((Get-MonoSec) - $script:wakeRecoveryStartedMono) * 1000.0))
        Write-DaemonLog "Wake recovery complete in ${elMs}ms on profile $actProfLabel ($($script:wakeRecoveryReason))"
        return
    }

    if ($nowMono -ge $script:wakeRecoveryDeadlineMono) {
        $script:wakeRecoveryPending = $false
        $script:lastHasNet = $false
        $script:lastNetFingerprint = ""
        $script:lastHealthProbeAt = (Get-Date).AddSeconds(-($script:healthIntervalSec - 5))
        $script:lastHealthProbeMono = $nowMono - [double]($script:healthIntervalSec - 5)
        try { [UnityMeshNetWatcher]::ConsumeWake() | Out-Null } catch {}
        Write-DaemonLog "Wake: Wi-Fi/VPN server not reachable yet after 25s; waiting for network return."
    }
}

function Invoke-WakeRecovery([string]$reason) {
    $nowMono = Get-MonoSec
    $shieldStalled = ($script:vpnEnabled -and ((-not [UnityMeshHttpProxyShield]::IsBackendReady) -or (-not [UnityMeshAppProxyShield]::IsBackendReady)))
    if ($script:wakeRecoveryPending -or ((-not $shieldStalled) -and (($nowMono - $script:lastWakeMono) -lt 4.0))) {
        try { [UnityMeshNetWatcher]::ConsumeWake() | Out-Null } catch {}
        return
    }
    $script:lastWakeAt = Get-Date
    $script:lastWakeMono = $nowMono
    if (-not $script:vpnEnabled) {
        try { [UnityMeshNetWatcher]::ConsumeWake() | Out-Null } catch {}
        try { [UnityMeshNetWatcher]::ConsumeNetChange(0) | Out-Null } catch {}
        return
    }
    Write-DaemonLog "Wake/resume recovery ($reason)..."
    try {
        [UnityMeshHttpProxyShield]::BeginRecovery()
        [UnityMeshAppProxyShield]::BeginRecovery()
    } catch {}
    Reset-HealthProbe
    Clear-AllProfilePenalties
    $script:healthFailCount = 0
    $script:failoverStreak = 0
    $script:highRttStreak = 0
    try { [UnityMeshNetWatcher]::ConsumeWake() | Out-Null } catch {}
    try { [UnityMeshNetWatcher]::ConsumeNetChange(0) | Out-Null } catch {}

    $script:wakeRecoveryReason       = $reason
    $script:wakeRecoveryStartedAt    = Get-Date
    $script:wakeRecoveryStartedMono  = $nowMono
    $script:wakeRecoveryDeadlineMono = $nowMono + 25.0
    $script:wakeRecoveryLastCheckMono = -10000.0
    $script:wakeRecoveryPending      = $true
    Step-WakeRecovery
}

function Invoke-NetChangeRecovery([string]$reason, $fp) {
    Refresh-NetCache -Force
    $plan = Get-ActiveTunPlan
    if ($script:vpnEnabled -and $fp.has_net) {
        Write-DaemonLog "Network change recovery ($reason): $($script:lastNetFingerprint) -> $($fp.fingerprint)"
        try {
            [UnityMeshHttpProxyShield]::BeginRecovery()
            [UnityMeshAppProxyShield]::BeginRecovery()
        } catch {}
        Reset-HealthProbe
        Clear-AllProfilePenalties
        $script:healthFailCount = 0
        $script:failoverStreak = 0
        $script:highRttStreak = 0
        $found = Select-WorkingProfile $reason $false
        Start-Xray $true | Out-Null
        if (-not $found) {
            $script:lastHealthProbeAt = (Get-Date).AddSeconds(-($script:healthIntervalSec - 3))
            $script:lastHealthProbeMono = (Get-MonoSec) - [double]($script:healthIntervalSec - 3)
        }
        if ($plan.need_singbox) {
            if ($plan.full_vpn -or -not $script:cachedTunUp -or $null -eq $script:sbProc -or $script:sbProc.HasExited -or ($script:cachedLocalDns -and $script:cachedLocalDns -ne $script:activeSingBoxLocalDns)) {
                Sync-SingBoxAndNrpt
            } else {
                Enforce-DiscordTunClean
                Flush-SystemDnsCache
            }
        } else {
            Flush-SystemDnsCache
        }
    }
}

function Start-GeodataAutoUpdateIfDue([switch]$Force) {
    if (-not $script:vpnEnabled) { return }
    $nowMono = Get-MonoSec
    if (-not $Force) {
        if (-not $script:lastHasNet -or $null -eq $script:connectedAt) { return }
        if (((Get-Date) - $script:connectedAt).TotalSeconds -lt 300) { return }
        if (($nowMono - $script:lastWakeMono) -lt 300.0) { return }
    }
    if ($null -ne $script:geodataWorkerProc -and (-not $script:geodataWorkerProc.HasExited)) { return }

    $due = $true
    if (-not $Force -and (Test-Path -LiteralPath $script:geodataLastCheckPath)) {
        try {
            $rawTs = ([System.IO.File]::ReadAllText($script:geodataLastCheckPath, $utf8NoBom)).Trim()
            [DateTime]$lastDt = [DateTime]::MinValue
            if ([DateTime]::TryParse($rawTs, [System.Globalization.CultureInfo]::InvariantCulture, [System.Globalization.DateTimeStyles]::RoundtripKind, [ref]$lastDt)) {
                if (([DateTime]::UtcNow - $lastDt.ToUniversalTime()).TotalDays -lt $script:geodataIntervalDays) {
                    $due = $false
                }
            }
        } catch {}
    }
    if (-not $due) { return }
    if ($Force) { $script:geodataManualPending = $true }

    $workerBody = @'
$ErrorActionPreference = 'Stop'
$base      = '__BASE__'
$binDir    = '__BINDIR__'
$logDir    = '__LOGDIR__'
$lastPath  = '__LASTPATH__'
$resPath   = '__RESPATH__'
$readyDir  = '__READYDIR__'
$stageDir  = Join-Path $logDir 'geodata-stage'
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)

try {
    if (Test-Path -LiteralPath $stageDir) { Remove-Item -LiteralPath $stageDir -Recurse -Force -ErrorAction SilentlyContinue }
    New-Item -ItemType Directory -Force -Path $stageDir | Out-Null

    $baseUrl = 'https://github.com/Loyalsoldier/v2ray-rules-dat/releases/latest/download'
    $changedNames = New-Object System.Collections.Generic.List[string]
    $expectedHashes = @{}
    $checkedCount = 0

    foreach ($name in @('geosite.dat', 'geoip.dat')) {
        $sumText = & curl.exe -fsSL -x http://127.0.0.1:10813 --connect-timeout 15 --max-time 20 ($baseUrl + '/' + $name + '.sha256sum') 2>$null
        if ($LASTEXITCODE -ne 0 -or [string]::IsNullOrWhiteSpace($sumText)) { continue }
        $firstTok = ((@($sumText) -join ' ').Trim() -split '\s+')[0].Trim().ToLowerInvariant()
        if ($firstTok -notmatch '^[0-9a-f]{64}$') { continue }
        $checkedCount++

        $localFile = Join-Path $binDir $name
        $localHash = ''
        if (Test-Path -LiteralPath $localFile) {
            $localHash = (Get-FileHash -LiteralPath $localFile -Algorithm SHA256).Hash.ToLowerInvariant()
        }
        if ($localHash -ne $firstTok) {
            $expectedHashes[$name] = $firstTok
            $changedNames.Add($name)
        }
    }

    if ($checkedCount -eq 0) {
        throw "Failed to fetch geodata checksums"
    }

    if ($changedNames.Count -eq 0) {
        if ($checkedCount -ge 2) {
            [System.IO.File]::WriteAllText($lastPath, ([DateTime]::UtcNow.ToString('o')), $utf8NoBom)
        }
        [System.IO.File]::WriteAllText($resPath, 'up_to_date', $utf8NoBom)
        Remove-Item -LiteralPath $stageDir -Recurse -Force -ErrorAction SilentlyContinue
        exit 0
    }

    foreach ($name in $changedNames) {
        $dst = Join-Path $stageDir $name
        & curl.exe -fsSL -x http://127.0.0.1:10813 --connect-timeout 15 --max-time 60 ($baseUrl + '/' + $name) -o $dst 2>$null
        if ($LASTEXITCODE -ne 0 -or (-not (Test-Path -LiteralPath $dst))) { throw "Download failed for $name" }
        if ((Get-Item -LiteralPath $dst).Length -lt 500000) { throw "Downloaded $name too small" }
        $gotHash = (Get-FileHash -LiteralPath $dst -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($gotHash -ne $expectedHashes[$name]) { throw "SHA256 mismatch for $name" }
    }

    foreach ($name in @('geosite.dat', 'geoip.dat')) {
        $stageFile = Join-Path $stageDir $name
        if (-not (Test-Path -LiteralPath $stageFile)) {
            $curFile = Join-Path $binDir $name
            if (Test-Path -LiteralPath $curFile) {
                Copy-Item -LiteralPath $curFile -Destination $stageFile -Force
            }
        }
    }

    $testCfg = Join-Path $base 'xray.runtime.json'
    if (-not (Test-Path -LiteralPath $testCfg)) { $testCfg = Join-Path $base 'xray-direct.json' }
    if (Test-Path -LiteralPath $testCfg) {
        $prevAsset = $env:XRAY_LOCATION_ASSET
        $env:XRAY_LOCATION_ASSET = $stageDir
        & (Join-Path $binDir 'xray.exe') run -test -c $testCfg *> $null
        $rc = $LASTEXITCODE
        $env:XRAY_LOCATION_ASSET = $prevAsset
        if ($rc -ne 0) { throw "xray -test failed with code $rc" }
    }

    if (Test-Path -LiteralPath $readyDir) { Remove-Item -LiteralPath $readyDir -Recurse -Force -ErrorAction SilentlyContinue }
    New-Item -ItemType Directory -Force -Path $readyDir | Out-Null
    foreach ($name in $changedNames) {
        Move-Item -LiteralPath (Join-Path $stageDir $name) -Destination (Join-Path $readyDir $name) -Force
    }
    [System.IO.File]::WriteAllText((Join-Path $readyDir 'ready.flag'), ($changedNames -join ','), $utf8NoBom)
    if ($checkedCount -ge 2) {
        [System.IO.File]::WriteAllText($lastPath, ([DateTime]::UtcNow.ToString('o')), $utf8NoBom)
    }
    [System.IO.File]::WriteAllText($resPath, ('updated:' + ($changedNames -join ',')), $utf8NoBom)
    Remove-Item -LiteralPath $stageDir -Recurse -Force -ErrorAction SilentlyContinue
    exit 0
} catch {
    try { [System.IO.File]::WriteAllText($resPath, 'error', $utf8NoBom) } catch {}
    if (Test-Path -LiteralPath $stageDir) { Remove-Item -LiteralPath $stageDir -Recurse -Force -ErrorAction SilentlyContinue }
    exit 1
}
'@
    $workerBody = $workerBody.Replace('__BASE__', $base).Replace('__BINDIR__', $binDir).Replace('__LOGDIR__', $logDir).Replace('__LASTPATH__', $script:geodataLastCheckPath).Replace('__RESPATH__', $script:geodataLastResultPath).Replace('__READYDIR__', $script:geodataReadyDir)
    try {
        if ($null -ne $script:geodataWorkerProc) {
            try { $script:geodataWorkerProc.Dispose() } catch {}
            $script:geodataWorkerProc = $null
        }
        [System.IO.File]::WriteAllText($script:geodataWorkerScript, $workerBody, [System.Text.Encoding]::UTF8)
        $script:geodataWorkerProc = Start-Process -FilePath "powershell.exe" `
            -ArgumentList @("-NoProfile", "-ExecutionPolicy", "Bypass", "-File", $script:geodataWorkerScript) `
            -WindowStyle Hidden `
            -PassThru
        if ($null -ne $script:geodataWorkerProc) {
            Write-DaemonLog "Started background geodata update check (PID=$($script:geodataWorkerProc.Id))."
        }
    } catch {
        Write-DaemonLog "WARNING: Failed to start geodata worker: $_"
    }
}

function Apply-PendingGeodataUpdate([switch]$Force) {
    $flagPath = Join-Path $script:geodataReadyDir "ready.flag"
    if ($null -ne $script:geodataWorkerProc -and $script:geodataWorkerProc.HasExited) {
        try { $script:geodataWorkerProc.Dispose() } catch {}
        $script:geodataWorkerProc = $null
        if (-not (Test-Path -LiteralPath $flagPath)) {
            $script:geodataManualPending = $false
        }
    }
    if (-not $script:vpnEnabled) { return }
    if (-not (Test-Path -LiteralPath $flagPath)) { return }
    $nowMono = Get-MonoSec
    $isImmediate = ($Force -or $script:geodataManualPending)
    if (-not $isImmediate) {
        if (($nowMono - $script:lastWakeMono) -lt 300.0 -or ($nowMono - $script:lastXrayStartedMono) -lt 120.0) { return }
    }
    $script:geodataManualPending = $false

    Write-DaemonLog "Applying validated geodata update..."
    $applied = @()
    $backups = @{}
    try {
        try {
            [UnityMeshHttpProxyShield]::BeginRecovery()
            [UnityMeshAppProxyShield]::BeginRecovery()
        } catch {}
        if ($script:xrayProc -and -not $script:xrayProc.HasExited) {
            Stop-Process -Id $script:xrayProc.Id -Force -ErrorAction SilentlyContinue
            try { $script:xrayProc.WaitForExit(2000) | Out-Null } catch {}
        }
        Stop-ByExactPath $xrayExe
        $stopDeadlineMono = (Get-MonoSec) + 3.0
        while ((Get-MonoSec) -lt $stopDeadlineMono) {
            $stillXray = @([System.Diagnostics.Process]::GetProcessesByName("xray"))
            $stillCnt = $stillXray.Count
            foreach ($sx in $stillXray) { try { $sx.Dispose() } catch {} }
            if ($stillCnt -eq 0 -and (-not (Test-PortListening 10894)) -and (-not (Test-PortListening 20808)) -and (-not (Test-PortListening 20812))) { break }
            Start-Sleep -Milliseconds 100
        }

        foreach ($name in @("geosite.dat", "geoip.dat")) {
            $readyFile = Join-Path $script:geodataReadyDir $name
            if (Test-Path -LiteralPath $readyFile) {
                $dstFile = Join-Path $binDir $name
                $bakFile = "$dstFile.bak"
                if (Test-Path -LiteralPath $dstFile) {
                    Copy-Item -LiteralPath $dstFile -Destination $bakFile -Force -ErrorAction Stop
                    $backups[$dstFile] = $bakFile
                }
                Copy-Item -LiteralPath $readyFile -Destination $dstFile -Force -ErrorAction Stop
                $applied += $name
            }
        }
        foreach ($bak in $backups.Values) {
            if (Test-Path -LiteralPath $bak) { Remove-Item -LiteralPath $bak -Force -ErrorAction SilentlyContinue }
        }
        Write-DaemonLog ("Geodata updated successfully: " + ($applied -join ", "))
    } catch {
        Write-DaemonLog "ERROR applying geodata update, rolling back: $_"
        foreach ($dstFile in $backups.Keys) {
            $bak = $backups[$dstFile]
            if (Test-Path -LiteralPath $bak) {
                try { Copy-Item -LiteralPath $bak -Destination $dstFile -Force -ErrorAction SilentlyContinue } catch {}
                try { Remove-Item -LiteralPath $bak -Force -ErrorAction SilentlyContinue } catch {}
            }
        }
    } finally {
        if (Test-Path -LiteralPath $script:geodataReadyDir) {
            Remove-Item -LiteralPath $script:geodataReadyDir -Recurse -Force -ErrorAction SilentlyContinue
        }
        if ($script:vpnEnabled) {
            Start-Xray $true | Out-Null
        }
        Flush-SystemDnsCache
    }
}

function Diagnose-AppTraffic($app) {
    $appName = [string]$app.name
    $mode = [string]$app.mode
    $appPort = [int]$app.port
    $appHttpPort = [int]$app.http_port
    $exePath = [string]$app.exe
    $exeLeaf = if ([string]::IsNullOrWhiteSpace($exePath)) { "" } else { [System.IO.Path]::GetFileName($exePath).ToLowerInvariant() }

    $pids = @()
    if (-not [string]::IsNullOrWhiteSpace($exeLeaf)) {
        try {
            $procs = @(Get-CimInstance Win32_Process -Filter ("Name='" + $exeLeaf.Replace("'", "''") + "'") -ErrorAction SilentlyContinue)
            if (-not [string]::IsNullOrWhiteSpace($exePath) -and $procs.Count -gt 1) {
                $exact = @($procs | Where-Object { $_.ExecutablePath -and ($_.ExecutablePath.ToLowerInvariant() -eq $exePath.ToLowerInvariant()) })
                if ($exact.Count -gt 0) { $procs = $exact }
            }
            $pids = @($procs | ForEach-Object { [int]$_.ProcessId } | Where-Object { $_ -gt 0 })
        } catch {}
    }

    if (-not $script:vpnEnabled) {
        return ('{{"ok":true,"status":"off","app_name":"{0}","mode":"{1}","port":{2},"pids":{3},"via_proxy":0,"via_tun":0,"direct":0,"udp":0,"summary":"{4}","hint":"{5}","sample_direct":[]}}' -f `
            (Escape-JsonAscii $appName), (Escape-JsonAscii $mode), $appPort, $pids.Count,
            (Escape-JsonAscii "VPN сейчас выключен — весь трафик идёт напрямую."),
            (Escape-JsonAscii "Включите главный тумблер VPN на вкладке «Главная» и повторите проверку."))
    }

    if (-not [bool]$app.enabled) {
        return ('{{"ok":true,"status":"off","app_name":"{0}","mode":"{1}","port":{2},"pids":{3},"via_proxy":0,"via_tun":0,"direct":0,"udp":0,"summary":"{4}","hint":"{5}","sample_direct":[]}}' -f `
            (Escape-JsonAscii $appName), (Escape-JsonAscii $mode), $appPort, $pids.Count,
            (Escape-JsonAscii "Для этой программы VPN отключён в списке."),
            (Escape-JsonAscii "Включите переключатель рядом с программой и перезапустите её."))
    }

    if ($pids.Count -eq 0) {
        return ('{{"ok":true,"status":"idle","app_name":"{0}","mode":"{1}","port":{2},"pids":0,"via_proxy":0,"via_tun":0,"direct":0,"udp":0,"summary":"{3}","hint":"{4}","sample_direct":[]}}' -f `
            (Escape-JsonAscii $appName), (Escape-JsonAscii $mode), $appPort,
            (Escape-JsonAscii "Процесс не запущен."),
            (Escape-JsonAscii "Откройте программу (или нажмите ▶ рядом с ней) и нажмите «Повторить»."))
    }

    $viaProxy = 0
    $viaTun = 0
    $direct = 0
    $udpCount = 0
    $directSamples = New-Object System.Collections.Generic.List[string]

    try {
        $conns = @(Get-NetTCPConnection -OwningProcess $pids -ErrorAction SilentlyContinue)
        foreach ($c in $conns) {
            $stStr = [string]$c.State
            if ($stStr -ne "Established" -and $stStr -ne "SynSent") { continue }
            $remIp = [string]$c.RemoteAddress
            $remPort = [int]$c.RemotePort
            $locIp = [string]$c.LocalAddress

            $isLoop = ($remIp -eq "127.0.0.1" -or $remIp -eq "::1" -or $remIp -eq "0.0.0.0" -or $remIp -eq "::")
            $isLan = ($remIp -like "192.168.*" -or $remIp -like "10.*" -or $remIp -like "fe80:*" -or $remIp -like "169.254.*")
            if (-not $isLan -and $remIp -match '^172\.(1[6-9]|2[0-9]|3[0-1])\.') { $isLan = $true }

            if (($remIp -eq "127.0.0.1" -or $remIp -eq "::1") -and (($remPort -ge 10808 -and $remPort -le 10899) -or ($appPort -gt 0 -and $remPort -eq $appPort) -or ($appHttpPort -gt 0 -and $remPort -eq $appHttpPort))) {
                $viaProxy++
            } elseif ($locIp -eq "172.20.0.1" -or $locIp -eq "fdfe:dcba:9876::1" -or $remIp -like "198.18.*" -or $remIp -like "198.19.*") {
                $viaTun++
            } elseif ($isLoop -or $isLan) {
                continue
            } else {
                $direct++
                $ep = "${remIp}:${remPort}"
                if ($directSamples.Count -lt 5 -and ($directSamples -notcontains $ep)) {
                    $directSamples.Add($ep)
                }
            }
        }
        $udps = @(Get-NetUDPEndpoint -OwningProcess $pids -ErrorAction SilentlyContinue)
        $udpCount = $udps.Count
    } catch {}

    $status = "idle"
    $summary = ""
    $hint = ""
    $isTunApp = ($mode -in @("discord_tun", "serein_tun", "telegram_tun"))

    if ($viaProxy -gt 0 -or $viaTun -gt 0) {
        if ($direct -gt 0 -and -not $isTunApp) {
            $status = "warn"
            $summary = "Часть идёт через VPN (прокси: $viaProxy, Mini-TUN: $viaTun), но ещё $direct напрямую."
            $hint = "Старые сокеты остались в обход VPN до обновления маршрутов. Нажмите «Починить» ниже."
        } else {
            $status = "ok"
            $summary = "Трафик программы идёт через VPN (прокси: $viaProxy, Mini-TUN: $viaTun)."
            $hint = "Соединения маршрутизируются корректно."
        }
    } elseif ($direct -gt 0) {
        $status = "warn"
        $summary = "Все $direct активных соединений идут НАПРЯМУЮ в обход VPN!"
        if ($mode -in @("chromium_policy", "gecko")) {
            $hint = "Нажмите «Починить» — мы закроем фоновые процессы браузера, обновим политики/DNS и перезапустим его."
        } elseif ($mode -in @("chromium", "chromium_lnk")) {
            $hint = "Нажмите «Починить» — мы перезапустим программу с прокси-флагами --proxy-server и очистим DNS."
        } elseif ($isTunApp) {
            $hint = "Проверьте Mini-TUN и NRPT или нажмите «Починить» для перезапуска клиента через туннель."
        } else {
            $hint = "Нажмите «Починить» — мы добавим маршруты для прямых IP в Mini-TUN и перезапустим программу с прокси."
        }
    } else {
        $status = "idle"
        $summary = "Активных внешних TCP-соединений сейчас нет (процессов: $($pids.Count))."
        $hint = "Откройте страницу или запустите загрузку внутри программы и нажмите «Повторить»."
    }

    return ('{{"ok":true,"status":"{0}","app_name":"{1}","mode":"{2}","port":{3},"pids":{4},"via_proxy":{5},"via_tun":{6},"direct":{7},"udp":{8},"summary":"{9}","hint":"{10}","sample_direct":{11}}}' -f `
        (Escape-JsonAscii $status), (Escape-JsonAscii $appName), (Escape-JsonAscii $mode), $appPort, $pids.Count,
        $viaProxy, $viaTun, $direct, $udpCount, (Escape-JsonAscii $summary), (Escape-JsonAscii $hint),
        (Format-JsonStringArray $directSamples.ToArray()))
}

function Test-Ipv4InCidr([string]$ipStr, [string]$cidr) {
    try {
        $parts = $cidr.Split('/')
        if ($parts.Length -ne 2) { return $false }
        $prefix = [int]$parts[1]
        if ($prefix -lt 0 -or $prefix -gt 32) { return $false }
        [System.Net.IPAddress]$ipObj = $null
        [System.Net.IPAddress]$netObj = $null
        if (-not [System.Net.IPAddress]::TryParse($ipStr, [ref]$ipObj)) { return $false }
        if (-not [System.Net.IPAddress]::TryParse($parts[0], [ref]$netObj)) { return $false }
        $ib = $ipObj.GetAddressBytes()
        $nb = $netObj.GetAddressBytes()
        if ($ib.Length -ne 4 -or $nb.Length -ne 4) { return $false }
        [int64]$ipU = ([int64]$ib[0] -shl 24) -bor ([int64]$ib[1] -shl 16) -bor ([int64]$ib[2] -shl 8) -bor [int64]$ib[3]
        [int64]$netU = ([int64]$nb[0] -shl 24) -bor ([int64]$nb[1] -shl 16) -bor ([int64]$nb[2] -shl 8) -bor [int64]$nb[3]
        [int64]$mask = if ($prefix -eq 0) { [int64]0 } else { (([int64]0xFFFFFFFFL) -shl (32 - $prefix)) -band [int64]0xFFFFFFFFL }
        return (($ipU -band $mask) -eq ($netU -band $mask))
    } catch {
        return $false
    }
}

function Test-SafeExtraCidr([string]$cidr) {
    try {
        if ([string]::IsNullOrWhiteSpace($cidr)) { return $false }
        $parts = $cidr.Trim().Split('/')
        if ($parts.Length -ne 2) { return $false }
        [int]$prefix = 0
        if (-not [int]::TryParse($parts[1], [ref]$prefix)) { return $false }
        if ($prefix -lt 20 -or $prefix -gt 32) { return $false }

        [System.Net.IPAddress]$ipObj = $null
        if (-not [System.Net.IPAddress]::TryParse($parts[0], [ref]$ipObj)) { return $false }
        $b = $ipObj.GetAddressBytes()
        if ($b.Length -ne 4) { return $false }
        $ipOnly = $ipObj.ToString()

        if ($ipOnly -match '^(127\.|10\.|192\.168\.|169\.254\.|0\.|198\.1[89]\.)') { return $false }
        if ($ipOnly -match '^172\.(1[6-9]|2\d|3[01])\.') { return $false }
        if ($b[0] -eq 100 -and $b[1] -ge 64 -and $b[1] -le 127) { return $false }
        if ($b[0] -ge 224) { return $false }
        if (Test-Ipv4InCidr $ipOnly "128.116.0.0/17") { return $false }

        foreach ($dnsResCidr in @(
            "1.1.1.0/24", "1.0.0.0/24", "8.8.8.0/24", "8.8.4.0/24",
            "9.9.9.0/24", "149.112.112.0/24", "77.88.8.0/24",
            "208.67.222.0/24", "208.67.220.0/24"
        )) {
            if (Test-Ipv4InCidr $ipOnly $dnsResCidr) { return $false }
        }
        if ($script:vpnServerHost -and ($script:vpnServerHost -match '^\d{1,3}(\.\d{1,3}){3}$')) {
            if (Test-Ipv4InCidr $script:vpnServerHost $cidr) { return $false }
            $vo = $script:vpnServerHost.Split('.')
            if (Test-Ipv4InCidr $ipOnly "$($vo[0]).$($vo[1]).$($vo[2]).0/24") { return $false }
        }
        if ($script:cachedLocalDns -and ($script:cachedLocalDns -match '^\d{1,3}(\.\d{1,3}){3}$')) {
            if (Test-Ipv4InCidr $script:cachedLocalDns $cidr) { return $false }
        }
        return $true
    } catch {
        return $false
    }
}

function Invoke-AppAutoFix($app) {
    $appName = [string]$app.name
    $mode = [string]$app.mode
    $appPort = [int]$app.port
    $appHttpPort = [int]$app.http_port
    $exePath = [string]$app.exe
    $exeLeaf = if ([string]::IsNullOrWhiteSpace($exePath)) { "" } else { [System.IO.Path]::GetFileName($exePath).ToLowerInvariant() }

    $didEnableVpn = $false
    $stateDirty = $false
    if (-not $script:vpnEnabled) {
        Enable-Vpn
        $didEnableVpn = $true
    }
    if (-not [bool]$app.enabled) {
        $app.enabled = $true
        if ($app.id -eq "discord") { $script:state.discord_tun_enabled = $true }
        $stateDirty = $true
        if ([int]$app.port -gt 0) {
            if (-not (Hot-UpdateXrayRouting)) {
                Start-Xray $true | Out-Null
            }
        }
    }

    $procs = @()
    $resolvedExe = ""
    if (-not [string]::IsNullOrWhiteSpace($exeLeaf)) {
        try {
            $rawProcs = @(Get-CimInstance Win32_Process -Filter ("Name='" + $exeLeaf.Replace("'", "''") + "'") -ErrorAction SilentlyContinue)
            $safeProcs = New-Object System.Collections.Generic.List[object]
            foreach ($pr in $rawProcs) {
                $prId = [int]$pr.ProcessId
                if ($prId -le 4 -or $prId -eq $PID) { continue }
                $prExe = [string]$pr.ExecutablePath
                if (-not [string]::IsNullOrWhiteSpace($prExe)) {
                    if (-not (Test-SafeLocalAppExe $prExe)) { continue }
                    if (-not [bool]$app.builtin -and -not [string]::IsNullOrWhiteSpace($exePath)) {
                        if ($prExe.ToLowerInvariant() -ne $exePath.Trim().Trim('"').ToLowerInvariant()) { continue }
                    }
                } elseif (-not [bool]$app.builtin) {
                    continue
                }
                try {
                    $gp = Get-Process -Id $prId -ErrorAction SilentlyContinue
                    if ($null -eq $gp -or $gp.SessionId -eq 0) { continue }
                } catch { continue }

                $safeProcs.Add($pr)
                if ([string]::IsNullOrWhiteSpace($resolvedExe) -and $prExe -and (Test-Path -LiteralPath $prExe -PathType Leaf)) {
                    $resolvedExe = $prExe
                }
            }
            $procs = $safeProcs.ToArray()
        } catch {}
    }
    $pids = @($procs | ForEach-Object { [int]$_.ProcessId } | Where-Object { $_ -gt 0 })

    $addedCidrs = New-Object System.Collections.Generic.List[string]
    if (-not [bool]$app.builtin -and ($mode -in @("proxy_env", "chromium")) -and $pids.Count -gt 0) {
        $existingRoutes = @()
        try {
            $existingRoutes = @(Get-NetRoute -InterfaceAlias "unitymesh-discord" -AddressFamily IPv4 -ErrorAction SilentlyContinue | ForEach-Object { [string]$_.DestinationPrefix })
        } catch {}
        $currentExtra = New-Object System.Collections.Generic.List[string]
        if (-not [string]::IsNullOrWhiteSpace([string]$app.extra_cidrs)) {
            foreach ($tok in ([string]$app.extra_cidrs -split '[,;\s]+')) {
                $c = $tok.Trim()
                if ((Test-SafeExtraCidr $c) -and ($currentExtra -notcontains $c)) {
                    $currentExtra.Add($c)
                }
            }
        }

        try {
            $conns = @(Get-NetTCPConnection -OwningProcess $pids -ErrorAction SilentlyContinue)
            foreach ($c in $conns) {
                $stStr = [string]$c.State
                if ($stStr -ne "Established" -and $stStr -ne "SynSent") { continue }
                $remIp = [string]$c.RemoteAddress
                $locIp = [string]$c.LocalAddress
                if ($remIp -notmatch '^\d{1,3}(\.\d{1,3}){3}$') { continue }
                if ($locIp -eq "172.20.0.1") { continue }

                $octs = $remIp.Split('.')
                $subnet24 = "$($octs[0]).$($octs[1]).$($octs[2]).0/24"
                if (-not (Test-SafeExtraCidr $subnet24)) { continue }

                $covered = $false
                foreach ($er in $existingRoutes) {
                    if (Test-Ipv4InCidr $remIp $er) { $covered = $true; break }
                }
                if (-not $covered) {
                    foreach ($ce in $currentExtra) {
                        if (Test-Ipv4InCidr $remIp $ce) { $covered = $true; break }
                    }
                }
                if (-not $covered -and $currentExtra.Count -lt 16) {
                    if ($currentExtra -notcontains $subnet24) {
                        $currentExtra.Add($subnet24)
                        $addedCidrs.Add($subnet24)
                    }
                }
            }
        } catch {}

        if ($addedCidrs.Count -gt 0) {
            $app.extra_cidrs = ($currentExtra -join ", ")
            $stateDirty = $true
            Write-DaemonLog "AutoFix learned CIDRs for '$appName': $($addedCidrs -join ', ')"
        }
    }

    if ($stateDirty) {
        Save-State
    }

    Apply-BrowserAutoConfig $app
    if ($app.id -eq "spotify") { Sync-SpotifyPrefs }
    Sync-WebViewProxyPolicies
    $isTunModeApp = ($mode -in @("discord_tun", "serein_tun", "telegram_tun"))
    if ($addedCidrs.Count -gt 0 -or $isTunModeApp -or ($stateDirty -and (-not $didEnableVpn))) {
        Sync-SingBoxAndNrpt
    }
    Flush-SystemDnsCache

    $killedCount = 0
    if ($pids.Count -gt 0) {
        foreach ($procId in $pids) {
            try {
                Stop-Process -Id $procId -Force -ErrorAction SilentlyContinue
                $killedCount++
            } catch {}
        }
        $waitDeadline = (Get-Date).AddMilliseconds(1500)
        while ((Get-Date) -lt $waitDeadline) {
            $stillAlive = $false
            foreach ($procId in $pids) {
                if (Get-Process -Id $procId -ErrorAction SilentlyContinue) {
                    $stillAlive = $true
                    break
                }
            }
            if (-not $stillAlive) { break }
            Start-Sleep -Milliseconds 100
        }
    }

    $launchExe = ""
    if ((Test-SafeLocalAppExe $exePath) -and (Test-Path -LiteralPath $exePath -PathType Leaf)) {
        $launchExe = $exePath
    } elseif ((Test-SafeLocalAppExe $resolvedExe)) {
        $launchExe = $resolvedExe
    }

    $relaunch = (-not [string]::IsNullOrWhiteSpace($launchExe))
    $relaunchJson = if ($relaunch) { "true" } else { "false" }
    $msg = "Готово: закрыто процессов=$killedCount"
    if ($addedCidrs.Count -gt 0) { $msg += ", добавлено подсетей=$($addedCidrs.Count)" }
    if ($relaunch) { $msg += ", перезапуск..." }

    Write-DaemonLog "AutoFix app='$appName' killed=$killedCount addedCidrs=$($addedCidrs.Count) relaunch=$relaunch exe='$launchExe'"
    return ('{{"ok":true,"relaunch":{0},"exe":"{1}","mode":"{2}","port":{3},"http_port":{4},"killed":{5},"added_cidrs":{6},"message":"{7}"}}' -f `
        $relaunchJson,
        (Escape-JsonAscii $launchExe),
        (Escape-JsonAscii $mode),
        $appPort,
        $appHttpPort,
        $killedCount,
        (Format-JsonStringArray $addedCidrs.ToArray()),
        (Escape-JsonAscii $msg))
}

function Allocate-CustomPort {
    $used = @{}
    foreach ($a in $script:state.apps) {
        if ([int]$a.port -gt 0) { $used[[int]$a.port] = $true }
    }
    for ($p = 10820; $p -le 10890; $p++) {
        if (-not $used.ContainsKey($p) -and
            (-not (Test-PortListening $p)) -and
            (-not (Test-PortListening ($p + 100))) -and
            (-not (Test-PortListening ($p + 10000))) -and
            (-not (Test-PortListening ($p + 10100)))) {
            return $p
        }
    }
    return 0
}

function Get-StatusJson {
    $xrayRunning = ($null -ne $script:xrayProc -and -not $script:xrayProc.HasExited)
    $modeStr = if ($xrayRunning) { $script:xrayMode } else { "stopped" }
    $sbRunning = ($null -ne $script:sbProc -and -not $script:sbProc.HasExited)
    $socksOk = ($xrayRunning -and (Test-SocksListening))

    $uptimeSec = 0
    if ($script:vpnEnabled -and $null -ne $script:connectedAt) {
        $uptimeSec = [int][Math]::Max(0, ((Get-Date) - $script:connectedAt).TotalSeconds)
    }

    $disc = Get-AppById "discord"
    $discEnabled = ($null -ne $disc -and [bool]$disc.enabled)
    $prof = Get-ActiveProfile
    $allSubNodes = @(Get-AllSubscriptionNodes)

    $prefProf = if ([string]::IsNullOrWhiteSpace([string]$script:state.preferred_profile)) { "auto" } else { [string]$script:state.preferred_profile }
    $latMs = if ($script:vpnEnabled) { [int]$script:lastProbeRttMs } else { -1 }
    $custDirectArr = if ($script:state.custom_direct_domains) { [string[]]@($script:state.custom_direct_domains) } else { [string[]]@() }
    $custProxyArr = if ($script:state.custom_proxy_domains) { [string[]]@($script:state.custom_proxy_domains) } else { [string[]]@() }
    $actProfId = if ($null -ne $prof) { [string]$prof.id } else { "" }
    $actProfLabel = if ($null -ne $prof) { [string]$prof.label } else { "" }
    $actProfPort = if ($null -ne $prof) { [int]$prof.port } else { 0 }
    $srvHost = if ($prof -and $prof.host) {
        [string]$prof.host
    } elseif ($script:vpnServerHost) {
        [string]$script:vpnServerHost
    } else {
        ""
    }
    $subsCnt = [int]$script:subscriptions.Count
    $totalNodesCnt = [int]$allSubNodes.Count
    $b = { param([bool]$v) if ($v) { "true" } else { "false" } }
    return ('{{"vpn_enabled":{0},"discord_tun_enabled":{1},"autostart_vpn":{2},"bypass_ru":{3},"full_vpn":{24},"xray_running":{4},"xray_mode":"{5}","singbox_running":{6},"socks_listening":{7},"tun_up":{8},"tun_metric":{9},"default_route_iface":"{10}","nrpt_active":{11},"uptime_sec":{12},"active_profile":"{13}","active_profile_label":"{14}","active_port":{15},"preferred_profile":"{16}","latency_ms":{17},"custom_direct_domains":{18},"custom_proxy_domains":{19},"apps":{20},"server_host":"{21}","starting":{22},"subscriptions_count":{23},"total_nodes":{25}}}' -f `
        (& $b $script:vpnEnabled),
        (& $b $discEnabled),
        (& $b $script:state.autostart_vpn),
        (& $b ([bool]$script:state.bypass_ru)),
        (& $b $xrayRunning),
        (Escape-JsonAscii $modeStr),
        (& $b $sbRunning),
        (& $b $socksOk),
        (& $b $script:cachedTunUp),
        $script:cachedTunMet,
        (Escape-JsonAscii $script:cachedDefIface),
        (& $b $script:cachedNrpt),
        $uptimeSec,
        (Escape-JsonAscii $actProfId),
        (Escape-JsonAscii $actProfLabel),
        $actProfPort,
        (Escape-JsonAscii $prefProf),
        $latMs,
        (Format-JsonStringArray $custDirectArr),
        (Format-JsonStringArray $custProxyArr),
        (Format-AppsJson $script:state.apps),
        (Escape-JsonAscii $srvHost),
        (& $b $script:vpnStarting),
        $subsCnt,
        (& $b ([bool]$script:state.full_vpn)),
        $totalNodesCnt)
}

function Send-HttpResponse($client, [int]$statusCode, [string]$statusText, [string]$jsonBody) {
    try {
        $stream = $client.GetStream()
        $bodyBytes = $utf8NoBom.GetBytes($jsonBody)
        $crlf = [System.Text.Encoding]::ASCII.GetString(@(13, 10))
        $headerStr = (@(
            "HTTP/1.1 $statusCode $statusText",
            "Content-Type: application/json; charset=utf-8",
            "Content-Length: $($bodyBytes.Length)",
            "Connection: close",
            "",
            ""
        ) -join $crlf)
        $headerBytes = [System.Text.Encoding]::ASCII.GetBytes($headerStr)
        $stream.Write($headerBytes, 0, $headerBytes.Length)
        $stream.Write($bodyBytes, 0, $bodyBytes.Length)
        $stream.Flush()
    } catch {
    }
}

function Read-RawHttpRequest($stream) {
    $ms = New-Object System.IO.MemoryStream
    $buf = New-Object byte[] 4096
    $headerEnd = -1
    $ioSw = [System.Diagnostics.Stopwatch]::StartNew()
    while ($ms.Length -lt 16384 -and $ioSw.ElapsedMilliseconds -lt 4000) {
        $n = $stream.Read($buf, 0, $buf.Length)
        if ($n -le 0) { break }
        $ms.Write($buf, 0, $n)
        $arr = $ms.ToArray()
        for ($i = 0; $i -le ($arr.Length - 4); $i++) {
            if ($arr[$i] -eq 13 -and $arr[$i+1] -eq 10 -and $arr[$i+2] -eq 13 -and $arr[$i+3] -eq 10) {
                $headerEnd = $i
                break
            }
        }
        if ($headerEnd -ge 0) { break }
    }
    if ($ms.Length -ge 16384 -and $headerEnd -lt 0) { return [ordered]@{ error_code = 413; error_text = "Payload Too Large"; error_msg = "headers_too_large" } }
    if ($headerEnd -lt 0) {
        if ($ms.Length -eq 0) { return $null }
        return [ordered]@{ error_code = 400; error_text = "Bad Request"; error_msg = "malformed_http" }
    }

    $allBytes = $ms.ToArray()
    $headerText = [System.Text.Encoding]::ASCII.GetString($allBytes, 0, $headerEnd)
    $crlf = [System.Text.Encoding]::ASCII.GetString(@(13, 10))
    $lines = $headerText -split $crlf
    if ($lines.Length -eq 0) { return [ordered]@{ error_code = 400; error_text = "Bad Request"; error_msg = "empty_request" } }

    $parts = $lines[0].Split(' ')
    if ($parts.Length -lt 2) { return [ordered]@{ error_code = 400; error_text = "Bad Request"; error_msg = "malformed_request_line" } }
    $method = $parts[0].ToUpperInvariant()
    $rawPath = $parts[1]
    $qIdx = $rawPath.IndexOf('?')
    $path = if ($qIdx -ge 0) { $rawPath.Substring(0, $qIdx) } else { $rawPath }

    $headers = @{}
    for ($i = 1; $i -lt $lines.Length; $i++) {
        $line = $lines[$i]
        $colon = $line.IndexOf(':')
        if ($colon -gt 0) {
            $k = $line.Substring(0, $colon).Trim().ToLowerInvariant()
            $v = $line.Substring($colon + 1).Trim()
            $headers[$k] = $v
        }
    }

    if ($headers.ContainsKey("transfer-encoding") -and ($headers["transfer-encoding"].ToLowerInvariant() -match 'chunked')) {
        return [ordered]@{ error_code = 501; error_text = "Not Implemented"; error_msg = "chunked_unsupported" }
    }

    $contentLen = 0
    if ($headers.ContainsKey("content-length")) {
        if (-not [int]::TryParse($headers["content-length"], [ref]$contentLen)) {
            return [ordered]@{ error_code = 400; error_text = "Bad Request"; error_msg = "invalid_content_length" }
        }
    }
    if ($contentLen -lt 0) { return [ordered]@{ error_code = 400; error_text = "Bad Request"; error_msg = "invalid_content_length" } }
    if ($contentLen -gt 65536) { return [ordered]@{ error_code = 413; error_text = "Payload Too Large"; error_msg = "body_too_large" } }

    $bodyStart = $headerEnd + 4
    $bodyText = ""
    if ($contentLen -gt 0) {
        $bodyMs = New-Object System.IO.MemoryStream
        $already = $allBytes.Length - $bodyStart
        if ($already -gt 0) {
            $take = [Math]::Min($already, $contentLen)
            $bodyMs.Write($allBytes, $bodyStart, $take)
        }
        while ($bodyMs.Length -lt $contentLen -and $ioSw.ElapsedMilliseconds -lt 4000) {
            $rem = $contentLen - [int]$bodyMs.Length
            $n = $stream.Read($buf, 0, [Math]::Min($buf.Length, $rem))
            if ($n -le 0) { break }
            $bodyMs.Write($buf, 0, $n)
        }
        if ($bodyMs.Length -lt $contentLen) { return [ordered]@{ error_code = 400; error_text = "Bad Request"; error_msg = "incomplete_body" } }
        $bodyText = [System.Text.Encoding]::UTF8.GetString($bodyMs.ToArray())
    }

    return [ordered]@{
        method  = $method
        path    = $path
        headers = $headers
        body    = $bodyText
    }
}

function Parse-JsonBody([string]$rawBody) {
    if ([string]::IsNullOrWhiteSpace($rawBody)) { return $null }
    try {
        return ($rawBody | ConvertFrom-Json)
    } catch {
        return $null
    }
}

function Handle-ControlRequest($client) {
    try {
        $client.ReceiveTimeout = 2000
        $client.SendTimeout = 65000
        $stream = $client.GetStream()
        $req = Read-RawHttpRequest $stream
        if ($null -eq $req) { return }
        if ($req.Contains("error_code")) {
            Send-HttpResponse $client ([int]$req.error_code) ([string]$req.error_text) ('{"error":"' + (Escape-JsonAscii ([string]$req.error_msg)) + '"}')
            return
        }

        $reqToken = ""
        if ($req.headers.ContainsKey("x-unitymesh-token")) {
            $reqToken = $req.headers["x-unitymesh-token"]
        }
        if ([string]::IsNullOrEmpty($authToken) -or (-not ($reqToken -ceq $authToken))) {
            Send-HttpResponse $client 403 "Forbidden" '{"error":"forbidden"}'
            return
        }

        $routeKey = "$($req.method) $($req.path)"
        if ($script:vpnStarting -and $routeKey -ne "GET /status" -and $routeKey -ne "POST /vpn/disable") {
            Send-HttpResponse $client 503 "Service Unavailable" '{"error":"starting"}'
            return
        }
        switch ($routeKey) {
            "GET /status" {
                Send-HttpResponse $client 200 "OK" (Get-StatusJson)
            }
            "POST /profiles/probe" {
                Send-HttpResponse $client 200 "OK" '{"results":{}}'
            }
            "POST /vpn/on" {
                Enable-Vpn
                Send-HttpResponse $client 200 "OK" (Get-StatusJson)
            }
            "POST /vpn/off" {
                Disable-Vpn
                Send-HttpResponse $client 200 "OK" (Get-StatusJson)
            }
            "POST /vpn/disable" {
                $script:daemonShutdownRequested = $true
                Disable-Vpn -CleanupHooks
                Send-HttpResponse $client 200 "OK" (Get-StatusJson)
            }
            "POST /vpn/reconnect" {
                Write-DaemonLog "Reconnect requested"
                if (-not $script:vpnEnabled) {
                    Enable-Vpn
                } else {
                    $script:vpnStarting = $true
                    try {
                        $script:failoverStreak = 0
                        $script:highRttStreak = 0
                        Reset-HealthProbe
                        $script:healthFailCount = 0
                        $found = Select-WorkingProfile "manual reconnect" $true $false
                        if (-not $found) {
                            $null = Select-WorkingProfile "manual reconnect fallback" $true $true
                        }
                        $plan = Get-ActiveTunPlan
                        Start-Xray $true | Out-Null
                        if ($plan.need_singbox) {
                            Refresh-NetCache -Force
                            $tunUp = ($null -ne (Get-NetIPInterface -InterfaceAlias "unitymesh-discord" -AddressFamily IPv4 -ErrorAction SilentlyContinue))
                            $dnsChanged = ($script:cachedLocalDns -and $script:activeSingBoxLocalDns -and ($script:cachedLocalDns -ne $script:activeSingBoxLocalDns))
                            if ($plan.full_vpn -or -not $tunUp -or $null -eq $script:sbProc -or $script:sbProc.HasExited -or $dnsChanged) {
                                $sbOk = Start-SingBox $plan
                                if ($sbOk) {
                                    if ($plan.full_vpn) {
                                        Add-DiscordNrpt @() -GlobalRoot
                                    } else {
                                        Add-DiscordNrpt $plan.domains
                                    }
                                } else {
                                    Remove-DiscordNrpt
                                }
                            } else {
                                Enforce-DiscordTunClean
                                Flush-SystemDnsCache
                            }
                        } else {
                            Stop-SingBox
                            Remove-DiscordNrpt
                            Flush-SystemDnsCache
                        }
                        if ($null -eq $script:connectedAt) { $script:connectedAt = Get-Date }
                        Refresh-NetCache -Force
                        $fp = Get-NetFingerprint
                        $script:lastHasNet = $fp.has_net
                        $script:lastNetFingerprint = $fp.fingerprint
                    } finally {
                        $script:vpnStarting = $false
                    }
                }
                Send-HttpResponse $client 200 "OK" (Get-StatusJson)
            }
            "POST /config/profile" {
                $payload = Parse-JsonBody $req.body
                if ($null -eq $payload) {
                    Send-HttpResponse $client 400 "Bad Request" '{"error":"invalid_json"}'
                    return
                }
                $reqProf = ([string]$payload.profile).Trim()
                $validProf = ($reqProf -eq "auto")
                if (-not $validProf -and $reqProf.StartsWith("sub_auto_")) {
                    $validProf = ($null -ne (Get-SubscriptionById $reqProf.Substring(9)))
                }
                if (-not $validProf) {
                    $validProf = ($null -ne (Get-ProfileById $reqProf))
                }
                if (-not $validProf) {
                    Send-HttpResponse $client 400 "Bad Request" '{"error":"invalid_profile"}'
                    return
                }
                $autoConnectReq = ($null -ne $payload.auto_connect -and [bool]$payload.auto_connect)
                $script:state.preferred_profile = $reqProf
                if ($reqProf -eq "auto") {
                    Save-State
                    Write-DaemonLog "VPN profile mode -> auto (fresh race)"
                    if ($script:vpnEnabled) {
                        $null = Select-WorkingProfile "switched to auto (fresh race)" $false $false $true
                    } else {
                        $allFirst = @(Get-AllSubscriptionNodes)
                        if ($allFirst.Count -gt 0) {
                            $script:state.active_profile = [string]$allFirst[0].id
                            $script:vpnServerHost = [string]$allFirst[0].host
                        } else {
                            $script:state.active_profile = ""
                            $script:vpnServerHost = ""
                        }
                        Save-State
                    }
                } elseif ($reqProf.StartsWith("sub_auto_")) {
                    $subTargetId = $reqProf.Substring(9)
                    Clear-AllProfilePenalties
                    Save-State
                    Write-DaemonLog "VPN profile mode -> $reqProf"
                    if ($script:vpnEnabled) {
                        $okSub = Select-WorkingSubAutoProfile $subTargetId "switched to sub_auto" ""
                        if (-not $okSub) {
                            Write-DaemonLog "WARNING: Subscription auto-select ($subTargetId) found no working node on switch."
                            $subObjFb = Get-SubscriptionById $subTargetId
                            if ($subObjFb -and $subObjFb.nodes.Count -gt 0 -and (-not ([string]$script:state.active_profile).StartsWith("sub_" + $subTargetId + "_"))) {
                                $script:state.active_profile = [string]$subObjFb.nodes[0].id
                                $script:vpnServerHost = [string]$subObjFb.nodes[0].host
                                Save-State
                            }
                        }
                    } elseif (-not $autoConnectReq) {
                        $subObj = Get-SubscriptionById $subTargetId
                        if ($subObj -and $subObj.nodes.Count -gt 0) {
                            $script:state.active_profile = [string]$subObj.nodes[0].id
                            $script:vpnServerHost = [string]$subObj.nodes[0].host
                            Save-State
                        }
                    }
                } else {
                    Save-State
                    Write-DaemonLog "Pinned VPN profile -> $reqProf"
                    $pinnedTarget = Get-ProfileById $reqProf
                    if ($pinnedTarget) { $script:vpnServerHost = [string]$pinnedTarget.host }
                    else { $script:vpnServerHost = "" }
                    if ($script:vpnEnabled) {
                        $foundPin = Select-WorkingProfile "manual pin $reqProf" $false $true
                        if (-not $foundPin -and $script:state.active_profile -ne $reqProf) {
                            $script:state.active_profile = $reqProf
                            Save-State
                        }
                    } elseif (-not $autoConnectReq) {
                        $script:state.active_profile = $reqProf
                        Save-State
                    }
                }
                if ((-not $script:vpnEnabled) -and $autoConnectReq) {
                    Enable-Vpn
                } elseif ($script:vpnEnabled) {
                    Reset-HealthProbe
                    $script:healthFailCount = 0
                    $script:failoverStreak = 0
                    $script:highRttStreak = 0
                    Start-Xray $true | Out-Null
                    if ([bool]$script:state.full_vpn) {
                        Sync-SingBoxAndNrpt
                    } else {
                        Flush-SystemDnsCache
                    }
                }
                Send-HttpResponse $client 200 "OK" (Get-StatusJson)
            }
            "POST /config/reselect" {
                $payload = Parse-JsonBody $req.body
                $excludeCur = $true
                if ($null -ne $payload -and $null -ne $payload.exclude_current) {
                    $excludeCur = [bool]$payload.exclude_current
                }
                $allNodes = @(Get-AllSubscriptionNodes)
                if ($allNodes.Count -eq 0) {
                    Send-HttpResponse $client 400 "Bad Request" '{"error":"no_subscription_nodes"}'
                    return
                }
                Clear-AllProfilePenalties
                $cur = Get-ActiveProfile
                $curId = if ($cur) { [string]$cur.id } else { "" }
                $pref = [string]$script:state.preferred_profile
                if (-not [string]::IsNullOrWhiteSpace($pref) -and $pref -ne "auto" -and (-not $pref.StartsWith("sub_auto_"))) {
                    $script:state.preferred_profile = "auto"
                    $pref = "auto"
                    Save-State
                }
                $exclId = if ($excludeCur -and $allNodes.Count -gt 1) { $curId } else { "" }
                $selected = $false
                if ($pref -and $pref.StartsWith("sub_auto_")) {
                    $subTargetId = $pref.Substring(9)
                    $subObj = Get-SubscriptionById $subTargetId
                    $subExcl = if ($excludeCur -and $subObj -and $subObj.nodes.Count -gt 1) { $curId } else { "" }
                    $selected = Select-WorkingSubAutoProfile $subTargetId "manual reselect" $subExcl
                    if (-not $selected -and (-not [string]::IsNullOrEmpty($subExcl))) {
                        $selected = Select-WorkingSubAutoProfile $subTargetId "manual reselect fallback" ""
                    }
                    if (-not $selected) {
                        $selected = Select-WorkingAllSubsAutoProfile "manual reselect sub fallback" $exclId
                    }
                } else {
                    $selected = Select-WorkingAllSubsAutoProfile "manual reselect" $exclId
                    if (-not $selected -and (-not [string]::IsNullOrEmpty($exclId))) {
                        $selected = Select-WorkingAllSubsAutoProfile "manual reselect fallback" ""
                    }
                }
                if ($script:vpnEnabled) {
                    Reset-HealthProbe
                    $script:healthFailCount = 0
                    $script:failoverStreak = 0
                    $script:highRttStreak = 0
                    if ($selected) {
                        Start-Xray $true | Out-Null
                        if ([bool]$script:state.full_vpn) {
                            Sync-SingBoxAndNrpt
                        } else {
                            Flush-SystemDnsCache
                        }
                    }
                }
                Send-HttpResponse $client 200 "OK" (Get-StatusJson)
            }
            "POST /config/autostart_vpn/on" {
                $script:state.autostart_vpn = $true
                Save-State
                Send-HttpResponse $client 200 "OK" (Get-StatusJson)
            }
            "POST /config/autostart_vpn/off" {
                $script:state.autostart_vpn = $false
                Save-State
                Send-HttpResponse $client 200 "OK" (Get-StatusJson)
            }
            "POST /config/bypass_ru/on" {
                $script:state.bypass_ru = $true
                Save-State
                Write-DaemonLog "Bypass RU enabled"
                if ($script:vpnEnabled) {
                    Start-Xray $true | Out-Null
                    $bpPlan = Get-ActiveTunPlan
                    if ($bpPlan.need_singbox) {
                        Sync-SingBoxAndNrpt
                    } else {
                        Flush-SystemDnsCache
                    }
                }
                Send-HttpResponse $client 200 "OK" (Get-StatusJson)
            }
            "POST /config/bypass_ru/off" {
                $script:state.bypass_ru = $false
                Save-State
                Write-DaemonLog "Bypass RU disabled"
                if ($script:vpnEnabled) {
                    Start-Xray $true | Out-Null
                    $bpPlan = Get-ActiveTunPlan
                    if ($bpPlan.need_singbox) {
                        Sync-SingBoxAndNrpt
                    } else {
                        Flush-SystemDnsCache
                    }
                }
                Send-HttpResponse $client 200 "OK" (Get-StatusJson)
            }
            "POST /config/full_vpn/on" {
                $script:state.full_vpn = $true
                Save-State
                Write-DaemonLog "Full VPN mode enabled"
                if ($script:vpnEnabled) {
                    if (-not (Hot-UpdateXrayRouting)) {
                        Start-Xray $true | Out-Null
                    }
                    Sync-SingBoxAndNrpt
                }
                Send-HttpResponse $client 200 "OK" (Get-StatusJson)
            }
            "POST /config/full_vpn/off" {
                $script:state.full_vpn = $false
                Save-State
                Write-DaemonLog "Full VPN mode disabled"
                if ($script:vpnEnabled) {
                    if (-not (Hot-UpdateXrayRouting)) {
                        Start-Xray $true | Out-Null
                    }
                    Sync-SingBoxAndNrpt
                }
                Send-HttpResponse $client 200 "OK" (Get-StatusJson)
            }
            "POST /config/domains" {
                $payload = Parse-JsonBody $req.body
                if ($null -eq $payload) {
                    Send-HttpResponse $client 400 "Bad Request" '{"error":"invalid_json"}'
                    return
                }
                $directList = @(Parse-DomainInput $payload.direct)
                $rawProxyList = @(Parse-DomainInput $payload.proxy)
                $proxyList = @()
                foreach ($pd in $rawProxyList) {
                    if ($directList -notcontains $pd) {
                        $proxyList += $pd
                    }
                }
                $script:state.custom_direct_domains = $directList
                $script:state.custom_proxy_domains = $proxyList
                Save-State
                Write-DaemonLog "Updated custom domains: direct=$($directList.Count), proxy=$($proxyList.Count)"
                if ($script:vpnEnabled) {
                    if (-not (Hot-UpdateXrayRouting)) {
                        Start-Xray $true | Out-Null
                    }
                    Sync-SingBoxAndNrpt
                }
                Send-HttpResponse $client 200 "OK" (Get-StatusJson)
            }
            "POST /domains/capture/start" {
                $off = [int64]0
                try {
                    if (Test-Path -LiteralPath $xrayAccessLog) {
                        $off = [int64](Get-Item -LiteralPath $xrayAccessLog -ErrorAction Stop).Length
                    }
                } catch {}
                $script:domCaptureStartOffset = $off
                $script:domCaptureStartedAt = Get-Date
                $script:domCaptureActive = $true
                Send-HttpResponse $client 200 "OK" '{"ok":true,"duration_sec":30}'
            }
            "GET /domains/capture" {
                Send-HttpResponse $client 200 "OK" (Get-CapturedDomainsJson)
            }
            "POST /domains/capture/stop" {
                $script:domCaptureActive = $false
                Send-HttpResponse $client 200 "OK" '{"ok":true}'
            }
            "POST /diag/leaks" {
                Send-HttpResponse $client 200 "OK" (Invoke-LeakAndIpCheckJson)
            }
            "POST /geodata/update" {
                if ($null -ne $script:geodataWorkerProc -and (-not $script:geodataWorkerProc.HasExited)) {
                    Send-HttpResponse $client 200 "OK" '{"started":false,"running":true,"message":"Обновление баз РФ уже выполняется..."}'
                } elseif (-not $script:vpnEnabled) {
                    Send-HttpResponse $client 200 "OK" '{"started":false,"running":false,"message":"Включите VPN, чтобы загрузить базы РФ"}'
                } else {
                    if (Test-Path -LiteralPath $script:geodataLastResultPath) {
                        Remove-Item -LiteralPath $script:geodataLastResultPath -Force -ErrorAction SilentlyContinue
                    }
                    Start-GeodataAutoUpdateIfDue -Force
                    Send-HttpResponse $client 200 "OK" '{"started":true,"running":true,"message":"Проверяем и загружаем geosite.dat / geoip.dat..."}'
                }
            }
            "POST /config/discord_tun/on" {
                $disc = Get-AppById "discord"
                if ($disc) { $disc.enabled = $true }
                $script:state.discord_tun_enabled = $true
                Save-State
                Sync-SingBoxAndNrpt
                Send-HttpResponse $client 200 "OK" (Get-StatusJson)
            }
            "POST /config/discord_tun/off" {
                $disc = Get-AppById "discord"
                if ($disc) { $disc.enabled = $false }
                $script:state.discord_tun_enabled = $false
                Save-State
                Sync-SingBoxAndNrpt
                Send-HttpResponse $client 200 "OK" (Get-StatusJson)
            }
            "POST /apps/toggle" {
                $payload = Parse-JsonBody $req.body
                if ($null -eq $payload) {
                    Send-HttpResponse $client 400 "Bad Request" '{"error":"invalid_json"}'
                    return
                }
                $app = Get-AppById ([string]$payload.id)
                if ($null -eq $app) {
                    Send-HttpResponse $client 404 "Not Found" '{"error":"app_not_found"}'
                    return
                }
                $newEnabled = [bool]$payload.enabled
                $app.enabled = $newEnabled
                if ($app.id -eq "discord") { $script:state.discord_tun_enabled = $newEnabled }
                Save-State
                Write-DaemonLog "Toggled app '$($app.id)' -> enabled=$newEnabled"

                if ([bool]$app.enabled) {
                    Apply-BrowserAutoConfig $app
                    if ($app.id -eq "spotify") { Sync-SpotifyPrefs }
                } else {
                    Remove-BrowserAutoConfig $app
                    if ($app.id -eq "spotify") { Remove-SpotifyProxyPrefs }
                }
                Sync-AppProxyShieldPorts
                if ([int]$app.port -gt 0) {
                    try { [UnityMeshAppProxyShield]::ClosePortSessions([int]$app.port) } catch {}
                }
                if ([int]$app.http_port -gt 0) {
                    try { [UnityMeshAppProxyShield]::ClosePortSessions([int]$app.http_port) } catch {}
                }
                $hasDomains = (-not [string]::IsNullOrWhiteSpace($app.domains))
                $hasExtraCidrs = (-not [string]::IsNullOrWhiteSpace([string]$app.extra_cidrs))
                $appLeaf = if ($app.exe) { [System.IO.Path]::GetFileName([string]$app.exe).ToLowerInvariant() } else { "" }
                $isTunMode = ($app.mode -in @("proxy_env", "chromium", "discord_tun", "serein_tun", "telegram_tun"))
                if ($script:vpnEnabled) {
                    if ([int]$app.port -gt 0) {
                        if (-not (Hot-UpdateXrayRouting)) {
                            Start-Xray $true | Out-Null
                        }
                    }
                    Sync-WebViewProxyPolicies
                    if ($app.id -eq "discord" -or $app.id -eq "serein" -or $app.id -eq "telegram" -or $app.id -eq "spotify" -or $appLeaf -eq "antigravity.exe" -or $hasDomains -or $hasExtraCidrs -or $isTunMode) {
                        Sync-SingBoxAndNrpt
                    }
                    Flush-SystemDnsCache
                } else {
                    Sync-WebViewProxyPolicies
                }
                Send-HttpResponse $client 200 "OK" (Get-StatusJson)
            }
            "POST /apps/diagnose" {
                $payload = Parse-JsonBody $req.body
                if ($null -eq $payload) {
                    Send-HttpResponse $client 400 "Bad Request" '{"error":"invalid_json"}'
                    return
                }
                $app = Get-AppById ([string]$payload.id)
                if ($null -eq $app) {
                    Send-HttpResponse $client 404 "Not Found" '{"error":"app_not_found"}'
                    return
                }
                Send-HttpResponse $client 200 "OK" (Diagnose-AppTraffic $app)
            }
            "POST /apps/autofix" {
                $payload = Parse-JsonBody $req.body
                if ($null -eq $payload) {
                    Send-HttpResponse $client 400 "Bad Request" '{"error":"invalid_json"}'
                    return
                }
                $app = Get-AppById ([string]$payload.id)
                if ($null -eq $app) {
                    Send-HttpResponse $client 404 "Not Found" '{"error":"app_not_found"}'
                    return
                }
                Send-HttpResponse $client 200 "OK" (Invoke-AppAutoFix $app)
            }
            "POST /service/repair" {
                Invoke-SelfHeal -FullRepair
                Send-HttpResponse $client 200 "OK" (Get-StatusJson)
            }
            "POST /browsers/rescan" {
                $added = Sync-InstalledBrowsers -ClearIgnored
                Sync-AppProxyShieldPorts
                if ($added -and $script:vpnEnabled) {
                    Start-Xray $true | Out-Null
                    Sync-SingBoxAndNrpt
                }
                Send-HttpResponse $client 200 "OK" (Get-StatusJson)
            }
            "POST /apps/add" {
                $payload = Parse-JsonBody $req.body
                if ($null -eq $payload) {
                    Send-HttpResponse $client 400 "Bad Request" '{"error":"invalid_json"}'
                    return
                }
                $name = ([string]$payload.name).Trim()
                $exe  = ([string]$payload.exe).Trim().Trim('"')
                $mode = ([string]$payload.mode).Trim()
                $doms = if ($null -ne $payload.domains) { ([string]$payload.domains).Trim() } else { "" }
                if ([string]::IsNullOrWhiteSpace($name) -or [string]::IsNullOrWhiteSpace($exe)) {
                    Send-HttpResponse $client 400 "Bad Request" '{"error":"missing_name_or_exe"}'
                    return
                }
                if (-not (Test-SafeLocalAppExe $exe)) {
                    Send-HttpResponse $client 400 "Bad Request" '{"error":"invalid_exe_path"}'
                    return
                }
                if ($mode -notin @("chromium_policy", "chromium_lnk", "chromium", "gecko", "proxy_env", "discord_tun", "serein_tun")) { $mode = "proxy_env" }

                $normExe = $exe.ToLowerInvariant()
                $exeLeaf = [System.IO.Path]::GetFileName($exe).ToLowerInvariant()
                $script:state.ignored_exes = @($script:state.ignored_exes | Where-Object { $_ -ne $normExe })
                $bSpec = Resolve-BrowserSpec $exe ""
                if ($exeLeaf -eq "serein.exe" -or $exeLeaf.Contains("serein")) {
                    $mode = "serein_tun"
                } elseif ($exeLeaf -in @("discord.exe", "discordptb.exe", "discordcanary.exe")) {
                    $mode = "discord_tun"
                } elseif ($bSpec) {
                    $mode = $bSpec.mode
                } elseif (($mode -notin @("discord_tun", "serein_tun")) -and (Test-IsChromiumApp $exe)) {
                    $mode = "chromium"
                }

                # Reactivate/update duplicate by normalized full path (leaf fallback only when either entry lacks a directory)
                $hasDirNew = ($exe.Contains("\") -or $exe.Contains("/"))
                foreach ($existing in $script:state.apps) {
                    $exPathNorm = ([string]$existing.exe).Trim().Trim('"').ToLowerInvariant()
                    $exLeaf = [System.IO.Path]::GetFileName($exPathNorm).ToLowerInvariant()
                    $hasDirEx = ($exPathNorm.Contains("\") -or $exPathNorm.Contains("/"))
                    $isMatch = ($exPathNorm -eq $normExe) -or (((-not $hasDirNew) -or (-not $hasDirEx)) -and ($exLeaf -eq $exeLeaf))
                    if ($isMatch) {
                        $existing.enabled = $true
                        if ($exe.Contains("\") -or $exe.Contains("/")) {
                            $existing.exe = $exe
                        }
                        if (-not [string]::IsNullOrWhiteSpace($doms)) {
                            $parsedExistingDoms = @(Parse-CleanDomains $doms)
                            if ($parsedExistingDoms.Count -gt 0) {
                                $existing.domains = ($parsedExistingDoms -join ", ")
                            }
                        }
                        Apply-BrowserAutoConfig $existing
                        Sync-WebViewProxyPolicies
                        Sync-AppProxyShieldPorts
                        Save-State
                        if ($existing.id -eq "spotify") { Sync-SpotifyPrefs }
                        if ($script:vpnEnabled) {
                            Start-Xray $true | Out-Null
                            Sync-SingBoxAndNrpt
                        }
                        Send-HttpResponse $client 200 "OK" (Get-StatusJson)
                        return
                    }
                }

                # Promote matching built-in entry if manually added after being hidden/newly installed
                $builtinMap = @{ "discord.exe" = "discord"; "serein.exe" = "serein"; "spotify.exe" = "spotify"; "telegram.exe" = "telegram" }
                if ($builtinMap.ContainsKey($exeLeaf)) {
                    $bId = $builtinMap[$exeLeaf]
                    $defEntry = (New-DefaultApps $true | Where-Object { $_.id -eq $bId } | Select-Object -First 1)
                    if ($defEntry) {
                        $defEntry.exe = $exe
                        $defEntry.enabled = $true
                        $script:state.apps = @($defEntry) + @($script:state.apps)
                        Save-State
                        if ($bId -eq "spotify") { Sync-SpotifyPrefs }
                        Sync-WebViewProxyPolicies
                        Sync-AppProxyShieldPorts
                        if ($script:vpnEnabled) {
                            Start-Xray $true | Out-Null
                            Sync-SingBoxAndNrpt
                        }
                        Send-HttpResponse $client 200 "OK" (Get-StatusJson)
                        return
                    }
                }

                $preset = Resolve-CustomAppPreset $exe
                $parsedDoms = @(Parse-CleanDomains $doms)
                if ($parsedDoms.Count -eq 0 -and $preset -and $preset.domains) {
                    $parsedDoms = @(Parse-CleanDomains ([string]$preset.domains))
                }
                $cleanDoms = $parsedDoms -join ", "

                $port = Allocate-CustomPort
                if ($port -le 0) {
                    Send-HttpResponse $client 409 "Conflict" '{"error":"port_pool_exhausted"}'
                    return
                }
                $httpPort = $port + 100
                $newId = "app-" + [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()

                $newApp = [ordered]@{
                    id        = $newId
                    name      = $name
                    exe       = $exe
                    mode      = $mode
                    port      = $port
                    http_port = $httpPort
                    enabled     = $true
                    builtin     = $false
                    domains     = $cleanDoms
                    extra_cidrs = ""
                }
                $script:state.apps = @($script:state.apps) + @($newApp)
                Save-State
                Apply-BrowserAutoConfig $newApp
                Sync-WebViewProxyPolicies
                Sync-AppProxyShieldPorts
                Write-DaemonLog "Added custom app id=$newId name='$name' exe='$exe' mode=$mode port=$port http=$httpPort domains='$cleanDoms'"

                if ($script:vpnEnabled) {
                    Start-Xray $true | Out-Null
                    Sync-SingBoxAndNrpt
                }
                Send-HttpResponse $client 200 "OK" (Get-StatusJson)
            }
            "POST /apps/remove" {
                $payload = Parse-JsonBody $req.body
                if ($null -eq $payload) {
                    Send-HttpResponse $client 400 "Bad Request" '{"error":"invalid_json"}'
                    return
                }
                $targetId = [string]$payload.id
                $app = Get-AppById $targetId
                if ($null -eq $app -or [bool]$app.builtin) {
                    Send-HttpResponse $client 400 "Bad Request" '{"error":"cannot_remove"}'
                    return
                }
                $hadDomains = (-not [string]::IsNullOrWhiteSpace($app.domains))
                $hadExtraCidrs = (-not [string]::IsNullOrWhiteSpace([string]$app.extra_cidrs))
                $remLeaf = [System.IO.Path]::GetFileName(([string]$app.exe).Trim()).ToLowerInvariant()
                $wasTunApp = ($app.mode -in @("proxy_env", "chromium", "discord_tun", "serein_tun", "telegram_tun"))
                $remExe = ([string]$app.exe).Trim().ToLowerInvariant()
                if (-not [string]::IsNullOrWhiteSpace($remExe) -and ($script:state.ignored_exes -notcontains $remExe)) {
                    $script:state.ignored_exes = @($script:state.ignored_exes) + @($remExe)
                }
                Remove-BrowserAutoConfig $app
                $script:state.apps = @($script:state.apps | Where-Object { $_.id -ne $targetId })
                Save-State
                Write-DaemonLog "Removed custom app id=$targetId name='$($app.name)'"

                Sync-WebViewProxyPolicies
                Sync-AppProxyShieldPorts
                if ($script:vpnEnabled) {
                    Start-Xray $true | Out-Null
                    if ($hadDomains -or $hadExtraCidrs -or $wasTunApp -or $remLeaf -eq "antigravity.exe") {
                        Sync-SingBoxAndNrpt
                    }
                }
                Send-HttpResponse $client 200 "OK" (Get-StatusJson)
            }
            "GET /subscriptions" {
                Send-HttpResponse $client 200 "OK" (Get-SubscriptionsJson)
            }
            "POST /subscriptions/add" {
                $payload = Parse-JsonBody $req.body
                if ($null -eq $payload -or [string]::IsNullOrWhiteSpace([string]$payload.url)) {
                    Send-HttpResponse $client 400 "Bad Request" '{"error":"missing_url"}'
                    return
                }
                $subUrl = ([string]$payload.url).Trim()
                if ($subUrl -notmatch '^https?://') {
                    Send-HttpResponse $client 400 "Bad Request" '{"error":"invalid_url"}'
                    return
                }
                $fetched = Fetch-SubscriptionPayload $subUrl
                if ($null -eq $fetched -or $fetched.uris.Count -eq 0) {
                    Send-HttpResponse $client 400 "Bad Request" '{"error":"fetch_or_parse_failed"}'
                    return
                }
                $subName = ([string]$payload.name).Trim()
                if ([string]::IsNullOrWhiteSpace($subName)) {
                    $subName = if ($fetched.title) { [string]$fetched.title } else { "Подписка" }
                }
                $existing = $null
                foreach ($es in $script:subscriptions) {
                    if ($es.url -eq $subUrl) { $existing = $es; break }
                }
                if ($null -ne $existing) {
                    $curActIdAdd = [string]$script:state.active_profile
                    $oldActNodeAdd = Get-ProfileById $curActIdAdd
                    $oldActUriAdd = if ($oldActNodeAdd -and $oldActNodeAdd.sub_id -eq $existing.id) { [string]$oldActNodeAdd.uri } else { "" }
                    $oldRtt = @{}
                    foreach ($on in $existing.nodes) { $oldRtt[$on.key] = $on.rtt_ms }
                    $candExisting = @{
                        id            = $existing.id
                        excluded_keys = $existing.excluded_keys
                        raw_uris      = ([System.Collections.ArrayList]@($fetched.uris))
                        nodes         = (New-Object System.Collections.ArrayList)
                    }
                    Rebuild-SubscriptionNodes $candExisting $oldRtt
                    if ($candExisting.nodes.Count -eq 0) {
                        Send-HttpResponse $client 400 "Bad Request" '{"error":"no_valid_nodes"}'
                        return
                    }
                    $existing.raw_uris = $candExisting.raw_uris
                    $existing.nodes = $candExisting.nodes
                    if ($subName -and (-not [string]::IsNullOrWhiteSpace([string]$payload.name) -or $fetched.title)) {
                        $existing.name = $subName
                    }
                    $existing.updated_at = (Get-Date -Format "yyyy-MM-dd HH:mm")
                    Save-Subscriptions
                    if ($curActIdAdd.StartsWith("sub_" + $existing.id + "_")) {
                        $newActNodeAdd = Get-ProfileById $curActIdAdd
                        $actChangedAdd = ($null -eq $newActNodeAdd) -or ([string]$newActNodeAdd.uri -ne $oldActUriAdd)
                        if ($actChangedAdd) {
                            if ($null -eq $newActNodeAdd) {
                                if ([string]$script:state.preferred_profile -eq $curActIdAdd) {
                                    $script:state.preferred_profile = "sub_auto_" + $existing.id
                                }
                                $script:state.active_profile = [string]$existing.nodes[0].id
                                $script:vpnServerHost = [string]$existing.nodes[0].host
                                Save-State
                            }
                            if ($script:vpnEnabled) {
                                if ($null -eq $newActNodeAdd) {
                                    $null = Select-WorkingSubAutoProfile $existing.id "subscription updated (active node removed)" ""
                                }
                                Start-Xray $true | Out-Null
                                if ([bool]$script:state.full_vpn) { Sync-SingBoxAndNrpt } else { Flush-SystemDnsCache }
                            }
                        }
                    }
                    Write-DaemonLog "Updated existing subscription id=$($existing.id) nodes=$($existing.nodes.Count)"
                    Send-HttpResponse $client 200 "OK" (Get-SubscriptionsJson)
                    return
                }
                $newId = "s" + ([Guid]::NewGuid().ToString("N").Substring(0, 6))
                $newSub = @{
                    id            = $newId
                    name          = $subName
                    url           = $subUrl
                    updated_at    = (Get-Date -Format "yyyy-MM-dd HH:mm")
                    excluded_keys = (New-Object System.Collections.ArrayList)
                    raw_uris      = ([System.Collections.ArrayList]@($fetched.uris))
                    nodes         = (New-Object System.Collections.ArrayList)
                }
                Rebuild-SubscriptionNodes $newSub $null
                if ($newSub.nodes.Count -eq 0) {
                    Send-HttpResponse $client 400 "Bad Request" '{"error":"no_valid_nodes"}'
                    return
                }
                [void]$script:subscriptions.Add($newSub)
                Save-Subscriptions
                if ([string]::IsNullOrWhiteSpace([string]$script:state.active_profile) -or ($null -eq (Get-ProfileById ([string]$script:state.active_profile)))) {
                    $script:state.preferred_profile = "auto"
                    $script:state.active_profile = [string]$newSub.nodes[0].id
                    $script:vpnServerHost = [string]$newSub.nodes[0].host
                    Save-State
                }
                Write-DaemonLog "Added subscription id=$newId name='$subName' nodes=$($newSub.nodes.Count)"
                Send-HttpResponse $client 200 "OK" (Get-SubscriptionsJson)
            }
            "POST /subscriptions/refresh" {
                $payload = Parse-JsonBody $req.body
                $reqId = if ($null -ne $payload) { if ($payload.id) { ([string]$payload.id).Trim() } elseif ($payload.sub_id) { ([string]$payload.sub_id).Trim() } else { "" } } else { "" }
                $sub = Get-SubscriptionById $reqId
                if ($null -eq $sub) {
                    Send-HttpResponse $client 404 "Not Found" '{"error":"sub_not_found"}'
                    return
                }
                $fetched = Fetch-SubscriptionPayload ([string]$sub.url)
                if ($null -eq $fetched -or $fetched.uris.Count -eq 0) {
                    Send-HttpResponse $client 400 "Bad Request" '{"error":"refresh_failed"}'
                    return
                }
                $curActIdRef = [string]$script:state.active_profile
                $oldActNodeRef = Get-ProfileById $curActIdRef
                $oldActUriRef = if ($oldActNodeRef -and $oldActNodeRef.sub_id -eq $sub.id) { [string]$oldActNodeRef.uri } else { "" }
                $oldRtt = @{}
                foreach ($on in $sub.nodes) { $oldRtt[$on.key] = $on.rtt_ms }
                $candSub = @{
                    id            = $sub.id
                    excluded_keys = $sub.excluded_keys
                    raw_uris      = ([System.Collections.ArrayList]@($fetched.uris))
                    nodes         = (New-Object System.Collections.ArrayList)
                }
                Rebuild-SubscriptionNodes $candSub $oldRtt
                if ($candSub.nodes.Count -eq 0 -and $candSub.excluded_keys.Count -eq 0) {
                    Send-HttpResponse $client 400 "Bad Request" '{"error":"no_valid_nodes"}'
                    return
                }
                $sub.raw_uris = $candSub.raw_uris
                $sub.nodes = $candSub.nodes
                $sub.updated_at = (Get-Date -Format "yyyy-MM-dd HH:mm")
                Save-Subscriptions
                if ($curActIdRef.StartsWith("sub_" + $sub.id + "_") -or [string]$script:state.preferred_profile -eq ("sub_auto_" + $sub.id)) {
                    $newActNodeRef = Get-ProfileById $curActIdRef
                    $actAffectedRef = ($curActIdRef.StartsWith("sub_" + $sub.id + "_") -and (($null -eq $newActNodeRef) -or ([string]$newActNodeRef.uri -ne $oldActUriRef)))
                    if ($actAffectedRef) {
                        if ($sub.nodes.Count -gt 0) {
                            if ($null -eq $newActNodeRef) {
                                if ([string]$script:state.preferred_profile -eq $curActIdRef) {
                                    $script:state.preferred_profile = "sub_auto_" + $sub.id
                                }
                                $script:state.active_profile = [string]$sub.nodes[0].id
                                $script:vpnServerHost = [string]$sub.nodes[0].host
                                Save-State
                            }
                            if ($script:vpnEnabled) {
                                if ($null -eq $newActNodeRef) {
                                    $null = Select-WorkingSubAutoProfile $sub.id "subscription refreshed (active node removed)" ""
                                }
                                Start-Xray $true | Out-Null
                                if ([bool]$script:state.full_vpn) { Sync-SingBoxAndNrpt } else { Flush-SystemDnsCache }
                            }
                        } else {
                            $script:state.preferred_profile = "auto"
                            $remNodesRef = @(Get-AllSubscriptionNodes)
                            if ($remNodesRef.Count -gt 0) {
                                $script:state.active_profile = [string]$remNodesRef[0].id
                                $script:vpnServerHost = [string]$remNodesRef[0].host
                                Save-State
                                if ($script:vpnEnabled) {
                                    $null = Select-WorkingProfile "subscription refreshed (0 active nodes left)" $false $false $true
                                    Start-Xray $true | Out-Null
                                    if ([bool]$script:state.full_vpn) { Sync-SingBoxAndNrpt } else { Flush-SystemDnsCache }
                                }
                            } else {
                                $script:state.active_profile = ""
                                $script:vpnServerHost = ""
                                Save-State
                                if ($script:vpnEnabled) { Disable-Vpn }
                            }
                        }
                    }
                }
                Write-DaemonLog "Refreshed subscription id=$($sub.id) active=$($sub.nodes.Count) excluded=$($sub.excluded_keys.Count)"
                Send-HttpResponse $client 200 "OK" (Get-SubscriptionsJson)
            }
            "POST /subscriptions/delete" {
                $payload = Parse-JsonBody $req.body
                $reqId = if ($null -ne $payload) { if ($payload.id) { ([string]$payload.id).Trim() } elseif ($payload.sub_id) { ([string]$payload.sub_id).Trim() } else { "" } } else { "" }
                $sub = Get-SubscriptionById $reqId
                if ($null -eq $sub) {
                    Send-HttpResponse $client 404 "Not Found" '{"error":"sub_not_found"}'
                    return
                }
                [void]$script:subscriptions.Remove($sub)
                Save-Subscriptions

                $curPref = [string]$script:state.preferred_profile
                $curAct = [string]$script:state.active_profile
                $needReconfigure = ($curPref -eq ("sub_auto_" + $reqId) -or $curPref.StartsWith("sub_" + $reqId + "_") -or $curAct.StartsWith("sub_" + $reqId + "_"))
                if ($needReconfigure) {
                    $script:state.preferred_profile = "auto"
                    $remNodes = @(Get-AllSubscriptionNodes)
                    if ($remNodes.Count -gt 0) {
                        $script:state.active_profile = [string]$remNodes[0].id
                        $script:vpnServerHost = [string]$remNodes[0].host
                        Save-State
                        if ($script:vpnEnabled) {
                            $null = Select-WorkingProfile "subscription deleted" $false $false $true
                            Start-Xray $true | Out-Null
                            if ([bool]$script:state.full_vpn) {
                                Sync-SingBoxAndNrpt
                            } else {
                                Flush-SystemDnsCache
                            }
                        }
                    } else {
                        $script:state.active_profile = ""
                        $script:vpnServerHost = ""
                        Save-State
                        if ($script:vpnEnabled) {
                            Disable-Vpn
                        }
                    }
                }
                Write-DaemonLog "Deleted subscription id=$reqId"
                Send-HttpResponse $client 200 "OK" (Get-SubscriptionsJson)
            }
            "POST /subscriptions/nodes/exclude" {
                $payload = Parse-JsonBody $req.body
                $subId = if ($null -ne $payload) { ([string]$payload.sub_id).Trim() } else { "" }
                $sub = Get-SubscriptionById $subId
                if ($null -eq $sub) {
                    Send-HttpResponse $client 404 "Not Found" '{"error":"sub_not_found"}'
                    return
                }
                $keysToExclude = @{}
                foreach ($k in @($payload.keys)) {
                    $ks = ([string]$k).Trim()
                    if (-not [string]::IsNullOrWhiteSpace($ks)) {
                        $keysToExclude[$ks] = $true
                        if ($sub.excluded_keys -notcontains $ks) {
                            [void]$sub.excluded_keys.Add($ks)
                        }
                    }
                }
                $oldRtt = @{}
                foreach ($on in $sub.nodes) { $oldRtt[$on.key] = $on.rtt_ms }
                Rebuild-SubscriptionNodes $sub $oldRtt
                Save-Subscriptions

                $curPref = [string]$script:state.preferred_profile
                $curAct = [string]$script:state.active_profile
                $activeWasDeleted = $false
                foreach ($ek in $keysToExclude.Keys) {
                    $delNodeId = "sub_" + $subId + "_" + $ek
                    if ($curPref -eq $delNodeId -or $curAct -eq $delNodeId) {
                        $activeWasDeleted = $true
                        break
                    }
                }
                if ($activeWasDeleted) {
                    if ($sub.nodes.Count -gt 0) {
                        if ($curPref -ne ("sub_auto_" + $subId)) {
                            $script:state.preferred_profile = "sub_auto_" + $subId
                        }
                        if ($script:vpnEnabled) {
                            $okSubEx = Select-WorkingSubAutoProfile $subId "active node excluded" ""
                            if (-not $okSubEx) {
                                $script:state.active_profile = [string]$sub.nodes[0].id
                                $script:vpnServerHost = [string]$sub.nodes[0].host
                                Save-State
                            }
                            Start-Xray $true | Out-Null
                            if ([bool]$script:state.full_vpn) {
                                Sync-SingBoxAndNrpt
                            } else {
                                Flush-SystemDnsCache
                            }
                        } else {
                            $script:state.active_profile = [string]$sub.nodes[0].id
                            Save-State
                        }
                    } else {
                        $script:state.preferred_profile = "auto"
                        $remNodesEx = @(Get-AllSubscriptionNodes)
                        if ($remNodesEx.Count -gt 0) {
                            $script:state.active_profile = [string]$remNodesEx[0].id
                            $script:vpnServerHost = [string]$remNodesEx[0].host
                            Save-State
                            if ($script:vpnEnabled) {
                                $null = Select-WorkingProfile "all sub nodes excluded" $false $false $true
                                Start-Xray $true | Out-Null
                                if ([bool]$script:state.full_vpn) {
                                    Sync-SingBoxAndNrpt
                                } else {
                                    Flush-SystemDnsCache
                                }
                            }
                        } else {
                            $script:state.active_profile = ""
                            $script:vpnServerHost = ""
                            Save-State
                            if ($script:vpnEnabled) {
                                Disable-Vpn
                            }
                        }
                    }
                }
                Write-DaemonLog "Excluded $($keysToExclude.Count) node(s) from subscription id=$subId (remaining=$($sub.nodes.Count))"
                Send-HttpResponse $client 200 "OK" (Get-SubscriptionsJson)
            }
            "POST /subscriptions/nodes/restore" {
                $payload = Parse-JsonBody $req.body
                $subId = if ($null -ne $payload) { if ($payload.sub_id) { ([string]$payload.sub_id).Trim() } elseif ($payload.id) { ([string]$payload.id).Trim() } else { "" } } else { "" }
                $sub = Get-SubscriptionById $subId
                if ($null -eq $sub) {
                    Send-HttpResponse $client 404 "Not Found" '{"error":"sub_not_found"}'
                    return
                }
                $sub.excluded_keys = New-Object System.Collections.ArrayList
                $oldRtt = @{}
                foreach ($on in $sub.nodes) { $oldRtt[$on.key] = $on.rtt_ms }
                Rebuild-SubscriptionNodes $sub $oldRtt
                Save-Subscriptions
                Write-DaemonLog "Restored excluded nodes for subscription id=$subId (total=$($sub.nodes.Count))"
                Send-HttpResponse $client 200 "OK" (Get-SubscriptionsJson)
            }
            "POST /subscriptions/probe" {
                $payload = Parse-JsonBody $req.body
                $subId = if ($null -ne $payload) { if ($payload.sub_id) { ([string]$payload.sub_id).Trim() } elseif ($payload.id) { ([string]$payload.id).Trim() } else { "" } } else { "" }
                $sub = Get-SubscriptionById $subId
                if ($null -eq $sub) {
                    Send-HttpResponse $client 404 "Not Found" '{"error":"sub_not_found"}'
                    return
                }
                $null = Test-NodesTcpFast @($sub.nodes) 1800
                Write-DaemonLog "Probed subscription id=$subId nodes=$($sub.nodes.Count)"
                Send-HttpResponse $client 200 "OK" (Get-SubscriptionsJson)
            }
            default {
                Send-HttpResponse $client 404 "Not Found" '{"error":"not_found"}'
            }
        }
    } catch {
        Write-DaemonLog "ERROR handling control request: $_"
        try { Send-HttpResponse $client 500 "Internal Server Error" '{"error":"internal_error"}' } catch {}
    } finally {
        try { $client.Close() } catch {}
    }
}

function Invoke-SelfHeal([switch]$FullRepair) {
    foreach ($reqBin in @($xrayExe, $sbExe)) {
        if (-not (Test-Path -LiteralPath $reqBin)) {
            Write-DaemonLog "WARNING (self-heal): missing core file $reqBin"
        }
    }

    if ([string]::IsNullOrWhiteSpace($script:authToken) -or -not (Test-Path -LiteralPath $tokenPath)) {
        try {
            $rngBytes = New-Object byte[] 24
            $rng = [System.Security.Cryptography.RandomNumberGenerator]::Create()
            $rng.GetBytes($rngBytes)
            $rng.Dispose()
            $newTok = (($rngBytes | ForEach-Object { $_.ToString("x2") }) -join "")
            [System.IO.File]::WriteAllText($tokenPath, $newTok, $utf8NoBom)
            & icacls.exe $tokenPath /inheritance:r /grant:r "*S-1-5-18:(F)" /grant:r "*S-1-5-32-544:(F)" /grant:r "*S-1-5-32-545:(R)" | Out-Null
            $script:authToken = $newTok
            Write-DaemonLog "Self-heal: regenerated missing auth.token"
        } catch {
            Write-DaemonLog "WARNING (self-heal): failed regenerating auth.token: $_"
        }
    }

    Get-ChildItem -LiteralPath $logDir -Filter "probe*.json" -File -ErrorAction SilentlyContinue | Remove-Item -Force -ErrorAction SilentlyContinue
    if (Test-Path -LiteralPath $probeDir) {
        Get-ChildItem -LiteralPath $probeDir -Filter "probe*.json" -File -ErrorAction SilentlyContinue | Remove-Item -Force -ErrorAction SilentlyContinue
    }
    if (-not $FullRepair) {
        Remove-DiscordNrpt
        return
    }

    Write-DaemonLog "Self-heal FULL REPAIR requested..."
    $wasEnabled = [bool]$script:vpnEnabled
    Reset-HealthProbe
    $script:healthFailCount = 0
    $script:failoverStreak = 0
    $script:highRttStreak = 0
    $script:socksDeadStreak = 0
    try {
        [UnityMeshHttpProxyShield]::BeginRecovery()
        [UnityMeshAppProxyShield]::BeginRecovery()
    } catch {}
    Stop-UnityMeshProcesses
    Remove-DiscordNrpt
    $null = Sync-SystemClockIfSkewed
    if ($wasEnabled) {
        Enable-Vpn
    } else {
        Disable-Vpn
    }
    Write-DaemonLog "Self-heal FULL REPAIR finished."
}

function Drain-PendingStatusRequests {
    if ($null -eq $script:controlListener) { return }
    try {
        $drainCnt = 0
        while ($script:controlListener.Pending() -and $drainCnt -lt 16 -and (-not $script:daemonShutdownRequested)) {
            $c = $script:controlListener.AcceptTcpClient()
            Handle-ControlRequest $c
            $drainCnt++
        }
    } catch {}
}

$listener = $null
try {
    Stop-UnityMeshProcesses
    Start-Sleep -Milliseconds 200
    Load-Subscriptions
    Load-State
    $hasAnySubNodes = (@(Get-AllSubscriptionNodes).Count -gt 0)
    $script:vpnStarting = ([bool]$script:state.autostart_vpn -and $hasAnySubNodes)
    $listener = New-Object System.Net.Sockets.TcpListener([System.Net.IPAddress]::Loopback, 10810)
    $listener.Start()
    $script:controlListener = $listener
    Write-DaemonLog "Control API listening on http://127.0.0.1:10810 (instant startup)"
    try {
        [UnityMeshHttpProxyShield]::Start(10813, 10894)
        Write-DaemonLog "HTTP Proxy Shield listening on 127.0.0.1:10813 -> 127.0.0.1:10894"
    } catch {
        Write-DaemonLog "WARNING: Failed to start HTTP proxy shield on :10813: $_"
    }
    Sync-AppProxyShieldPorts
    Drain-PendingStatusRequests

    if (-not $script:daemonShutdownRequested) {
        Invoke-SelfHeal
        Drain-PendingStatusRequests
    }
    if (-not $script:daemonShutdownRequested) {
        Sync-StartupApprovedState
        $null = Sync-InstalledBrowsers
        Sync-AppProxyShieldPorts
        Write-DaemonLog "Loaded state: autostart_vpn=$($script:state.autostart_vpn), apps=$($script:state.apps.Count), subs=$($script:subscriptions.Count)"

        $initFp = Get-NetFingerprint
        $script:lastHasNet = $initFp.has_net
        $script:lastNetFingerprint = $initFp.fingerprint
    }

    if (-not $script:daemonShutdownRequested) {
        if ($script:state.autostart_vpn -and (@(Get-AllSubscriptionNodes).Count -gt 0)) {
            Enable-Vpn
        } else {
            Disable-Vpn
            Apply-AllEnabledProxyHooks
        }
        $script:vpnStarting = $false
        Drain-PendingStatusRequests
    } else {
        $script:vpnStarting = $false
    }

    try { [UnityMeshNetWatcher]::Start() } catch {}
    $initMono = Get-MonoSec
    $lastWatchdogMono = $initMono
    $lastBrowserSyncMono = $initMono
    $lastLoopTick = Get-Date
    $lastUnbiasedSec = Get-UnbiasedSeconds
    while (-not $script:daemonShutdownRequested) {
        $now = Get-Date
        $nowMono = Get-MonoSec
        $wallJump = ($now - $lastLoopTick).TotalSeconds
        $script:lastLoopWallJumpSec = [double]$wallJump
        $curUnbiased = Get-UnbiasedSeconds
        $sleepSec = if ($lastUnbiasedSec -ge 0 -and $curUnbiased -ge 0) {
            $wallJump - ($curUnbiased - $lastUnbiasedSec)
        } else {
            $wallJump
        }
        $recentClockSync = (($nowMono - $script:lastClockSyncMono) -lt 5.0)
        if ($wallJump -ge 10 -and (-not $recentClockSync)) {
            if ($sleepSec -lt 6) {
                Write-DaemonLog "Detected CPU/scheduler stall ($([int]$wallJump)s, sleep=$([int]$sleepSec)s); keeping xray running."
                Reset-HealthProbe
                $script:healthFailCount = 0
                $script:lastHealthProbeAt = Get-Date
                $script:lastHealthProbeMono = $nowMono
            } else {
                Invoke-WakeRecovery "wake from sleep (wall=$([int]$wallJump)s, sleep=$([int]$sleepSec)s)"
            }
        }
        $lastLoopTick = Get-Date
        $lastUnbiasedSec = Get-UnbiasedSeconds

        $wakeEvt = $false
        $netEvt = $false
        try { $wakeEvt = [UnityMeshNetWatcher]::ConsumeWake() } catch {}
        try { $netEvt = [UnityMeshNetWatcher]::ConsumeNetChange(500) } catch {}

        if ($wakeEvt) {
            Invoke-WakeRecovery "system PowerMode Resume event"
            $lastLoopTick = Get-Date
            $lastUnbiasedSec = Get-UnbiasedSeconds
        } elseif ($netEvt -and (-not $script:wakeRecoveryPending)) {
            $fpEvt = Get-NetFingerprint
            if ($script:vpnEnabled -and $fpEvt.has_net -and ((-not $script:lastHasNet) -or ($fpEvt.fingerprint -ne $script:lastNetFingerprint))) {
                Invoke-NetChangeRecovery "system NetworkChange event" $fpEvt
                $lastLoopTick = Get-Date
                $lastUnbiasedSec = Get-UnbiasedSeconds
            }
            $script:lastHasNet = $fpEvt.has_net
            $script:lastNetFingerprint = $fpEvt.fingerprint
        }

        Step-WakeRecovery
        $postWakeNow = Get-Date
        $postWakeUnb = Get-UnbiasedSeconds
        if ($lastUnbiasedSec -ge 0 -and $postWakeUnb -ge 0 -and ((($postWakeNow - $lastLoopTick).TotalSeconds - ($postWakeUnb - $lastUnbiasedSec)) -lt 6.0)) {
            $lastLoopTick = $postWakeNow
            $lastUnbiasedSec = $postWakeUnb
        }

        $handledHttp = $false
        while ($listener.Pending() -and (-not $script:daemonShutdownRequested)) {
            $client = $listener.AcceptTcpClient()
            Handle-ControlRequest $client
            $handledHttp = $true
        }
        if ($script:daemonShutdownRequested) { break }
        if ($handledHttp) {
            $postHttpNow = Get-Date
            $postHttpUnb = Get-UnbiasedSeconds
            if ($lastUnbiasedSec -lt 0 -or $postHttpUnb -lt 0 -or ((($postHttpNow - $lastLoopTick).TotalSeconds - ($postHttpUnb - $lastUnbiasedSec)) -lt 6.0)) {
                $lastLoopTick = $postHttpNow
                $lastUnbiasedSec = $postHttpUnb
            }
        }

        $nowMono = Get-MonoSec
        if ($script:vpnEnabled -and (-not $script:wakeRecoveryPending)) {
            Step-HealthProbe
            $postHpNow = Get-Date
            $postHpUnb = Get-UnbiasedSeconds
            if ($lastUnbiasedSec -ge 0 -and $postHpUnb -ge 0 -and ((($postHpNow - $lastLoopTick).TotalSeconds - ($postHpUnb - $lastUnbiasedSec)) -lt 6.0)) {
                $lastLoopTick = $postHpNow
                $lastUnbiasedSec = $postHpUnb
            }
            if ($script:lastHasNet -and ($null -eq $script:healthProbeReq) -and
                (($nowMono - $script:lastXrayStartedMono) -ge 6.0) -and
                (($nowMono - $script:lastHealthProbeMono) -ge [double]$script:healthIntervalSec)) {
                $script:lastHealthProbeAt = Get-Date
                $script:lastHealthProbeMono = $nowMono
                Start-HealthProbe
            }
        }

        if (($nowMono - $lastBrowserSyncMono) -ge 1800.0) {
            $lastBrowserSyncMono = $nowMono
            Rotate-LogFile $daemonLog 1048576
            Sync-StartupApprovedState
            if (Sync-InstalledBrowsers -and $script:vpnEnabled) {
                Start-Xray $true | Out-Null
                Sync-SingBoxAndNrpt
            }
            Start-GeodataAutoUpdateIfDue
            $postBsNow = Get-Date
            $postBsUnb = Get-UnbiasedSeconds
            if ($lastUnbiasedSec -lt 0 -or $postBsUnb -lt 0 -or ((($postBsNow - $lastLoopTick).TotalSeconds - ($postBsUnb - $lastUnbiasedSec)) -lt 6.0)) {
                $lastLoopTick = $postBsNow
                $lastUnbiasedSec = $postBsUnb
            }
        }

        if (($nowMono - $lastWatchdogMono) -ge 5.0) {
            $lastWatchdogMono = $nowMono
            Apply-PendingGeodataUpdate
            Refresh-NetCache
            if (-not [UnityMeshHttpProxyShield]::IsListening) {
                Write-DaemonLog "Watchdog: HTTP proxy shield stopped; restarting :10813..."
                try { [UnityMeshHttpProxyShield]::Start(10813, 10894) } catch {}
            }
            if ((-not [UnityMeshAppProxyShield]::IsPortListening(10808)) -or (-not [UnityMeshAppProxyShield]::IsPortListening(10812))) {
                Write-DaemonLog "Watchdog: App proxy shield slot missing (:10808/:10812); syncing..."
                Sync-AppProxyShieldPorts
            }
            if ((-not $script:domCaptureActive) -and (($nowMono - $script:lastAccessLogTrimMono) -ge 60.0)) {
                $script:lastAccessLogTrimAt = Get-Date
                $script:lastAccessLogTrimMono = $nowMono
                try {
                    if ((Test-Path -LiteralPath $xrayAccessLog) -and ((Get-Item -LiteralPath $xrayAccessLog -ErrorAction Stop).Length -gt 524288)) {
                        $tfs = $null
                        try {
                            $tfs = [System.IO.FileStream]::new($xrayAccessLog, [System.IO.FileMode]::Open, [System.IO.FileAccess]::Write, [System.IO.FileShare]::ReadWrite)
                            $tfs.SetLength(0)
                        } finally {
                            if ($null -ne $tfs) { try { $tfs.Dispose() } catch {} }
                        }
                        $script:domCaptureStartOffset = [int64]0
                    }
                } catch {}
            }
            if ($script:vpnEnabled) {
                $curWProf = Get-ActiveProfile
                if ($null -eq $script:xrayProc -or $script:xrayProc.HasExited) {
                    $ec = if ($script:xrayProc) { $script:xrayProc.ExitCode } else { "null" }
                    Write-DaemonLog "Watchdog: xray.exe stopped (exit=$ec), restarting..."
                    $script:socksDeadStreak = 0
                    Start-Xray $true | Out-Null
                } elseif ($null -ne $curWProf -and $curWProf.network -eq "hy2_udp" -and ($null -eq $script:hy2Proc -or $script:hy2Proc.HasExited)) {
                    $hec = if ($script:hy2Proc) { $script:hy2Proc.ExitCode } else { "null" }
                    Write-DaemonLog "Watchdog: Hysteria2 relay stopped (exit=$hec), restarting..."
                    Start-Hy2Relay $curWProf | Out-Null
                } elseif ((-not $script:wakeRecoveryPending) -and ((Test-PortListening 10894) -and (Test-SocksListening))) {
                    $script:socksDeadStreak = 0
                    if ((-not [UnityMeshHttpProxyShield]::IsBackendReady) -or (-not [UnityMeshAppProxyShield]::IsBackendReady)) {
                        Write-DaemonLog "Watchdog: shields stuck not-ready while xray listening; re-arming SetBackendReady(true)."
                        try {
                            [UnityMeshHttpProxyShield]::SetVpnActive($true)
                            [UnityMeshHttpProxyShield]::SetBackendReady($true)
                            [UnityMeshAppProxyShield]::SetVpnActive($true)
                            [UnityMeshAppProxyShield]::SetBackendReady($true)
                        } catch {}
                    }
                } elseif (($nowMono - $script:lastXrayStartedMono) -ge 20.0) {
                    if (Test-SocksListening) {
                        $script:socksDeadStreak = 0
                    } else {
                        $script:socksDeadStreak++
                        if ($script:socksDeadStreak -ge 3) {
                            Write-DaemonLog "Watchdog: xray.exe alive (PID=$($script:xrayProc.Id)) but SOCKS :20808/:20812 unresponsive 3x; restarting..."
                            $script:socksDeadStreak = 0
                            Start-Xray $true | Out-Null
                        }
                    }
                }
            }
            $plan = Get-ActiveTunPlan
            if ($script:vpnEnabled -and $plan.need_singbox) {
                if ($null -eq $script:sbProc -or $script:sbProc.HasExited) {
                    if ($nowMono -ge $script:sbNextRetryMono) {
                        $ec = if ($script:sbProc) { $script:sbProc.ExitCode } else { "null" }
                        Write-DaemonLog "Watchdog: sing-box.exe stopped (exit=$ec), restarting..."
                        $sbWok = Start-SingBox $plan
                        if ($sbWok) {
                            $script:sbFailStreak = 0
                            $script:sbNextRetryMono = 0.0
                            if ($plan.full_vpn) { Add-DiscordNrpt @() -GlobalRoot } else { Add-DiscordNrpt $plan.domains }
                        } else {
                            $script:sbFailStreak++
                            $sbBackoff = [Math]::Min(60.0, [double](5 * $script:sbFailStreak))
                            $script:sbNextRetryMono = $nowMono + $sbBackoff
                            Remove-DiscordNrpt
                            Write-DaemonLog "Watchdog: sing-box restart failed (streak=$($script:sbFailStreak)); backing off ${sbBackoff}s."
                        }
                    }
                } elseif (($nowMono - $script:lastTunCleanMono) -ge 30.0) {
                    $script:lastTunCleanMono = $nowMono
                    Enforce-DiscordTunClean
                }
            }

            if ($script:vpnEnabled -and (-not $script:wakeRecoveryPending)) {
                $fp = Get-NetFingerprint
                if ($fp.has_net -and ((-not $script:lastHasNet) -or ($fp.fingerprint -ne $script:lastNetFingerprint))) {
                    Start-Sleep -Milliseconds 600
                    $fp = Get-NetFingerprint
                    if ($fp.has_net) {
                        Invoke-NetChangeRecovery "watchdog network/Wi-Fi change" $fp
                    }
                } elseif ($plan.need_singbox -and $fp.has_net -and $fp.dns -and $script:activeSingBoxLocalDns -and ($fp.dns -ne $script:activeSingBoxLocalDns)) {
                    Write-DaemonLog "Detected Wi-Fi/Router DNS change ($($script:activeSingBoxLocalDns) -> $($fp.dns)), reloading sing-box..."
                    Refresh-NetCache -Force
                    Sync-SingBoxAndNrpt
                    Flush-SystemDnsCache
                }
                $script:lastHasNet = $fp.has_net
                $script:lastNetFingerprint = $fp.fingerprint
            }
            $postWdNow = Get-Date
            $postWdUnb = Get-UnbiasedSeconds
            if ($lastUnbiasedSec -lt 0 -or $postWdUnb -lt 0 -or ((($postWdNow - $lastLoopTick).TotalSeconds - ($postWdUnb - $lastUnbiasedSec)) -lt 6.0)) {
                $lastLoopTick = $postWdNow
                $lastUnbiasedSec = $postWdUnb
            }
        }

        if ($script:wakeRecoveryPending) {
            Start-Sleep -Milliseconds 50
        } else {
            Start-Sleep -Milliseconds 100
        }
    }
} finally {
    Write-DaemonLog "Shutting down UnityMeshVPN daemon..."
    try { [UnityMeshNetWatcher]::Stop() } catch {}
    try { [UnityMeshAppProxyShield]::Stop() } catch {}
    try { [UnityMeshHttpProxyShield]::Stop() } catch {}
    try { Reset-HealthProbe } catch {}
    if ($listener) {
        try { $listener.Stop() } catch {}
    }
    try {
        if ($script:geodataWorkerProc) {
            try {
                if (-not $script:geodataWorkerProc.HasExited) {
                    Stop-Process -Id $script:geodataWorkerProc.Id -Force -ErrorAction SilentlyContinue
                }
            } catch {}
            try { $script:geodataWorkerProc.Dispose() } catch {}
            $script:geodataWorkerProc = $null
        }
    } catch {}
    try { Suspend-AllProxyHooks } catch { Write-DaemonLog "WARNING: Shutdown Suspend-AllProxyHooks error: $_" }
    try { Remove-DiscordNrpt } catch { Write-DaemonLog "WARNING: Shutdown Remove-DiscordNrpt error: $_" }
    try { Stop-UnityMeshProcesses } catch { Write-DaemonLog "WARNING: Shutdown Stop-UnityMeshProcesses error: $_" }
    try { Flush-SystemDnsCache } catch { Write-DaemonLog "WARNING: Shutdown Flush-SystemDnsCache error: $_" }
}
