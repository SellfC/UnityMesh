using System;
using System.Diagnostics;
using System.IO;
using System.Net;
using System.Net.Sockets;
using System.ServiceProcess;
using System.Text;
using System.Threading;
using Microsoft.Win32;

namespace UnityMeshServiceHost
{
    public class UnityMeshSvc : ServiceBase
    {
        private const string BaseDir = @"C:\Users\Public\Documents\UnityMeshVPN";
        private const string DaemonScript = BaseDir + @"\run-vpn.ps1";
        private const string TokenPath = BaseDir + @"\auth.token";
        private const string LogPath = BaseDir + @"\logs\service.log";
        private static readonly string PsExe = Path.Combine(
            Environment.GetFolderPath(Environment.SpecialFolder.System),
            @"WindowsPowerShell\v1.0\powershell.exe"
        );

        private volatile bool _stopping;
        private int _stopInitiated;
        private Thread _worker;
        private Process _child;
        private readonly object _procLock = new object();
        private static readonly object _logLock = new object();

        public UnityMeshSvc()
        {
            this.ServiceName = "UnityMeshVPN";
            this.CanStop = true;
            this.CanShutdown = true;
            this.AutoLog = false;
        }

        private static void WriteSvcLog(string msg)
        {
            lock (_logLock)
            {
                try
                {
                    string dir = Path.GetDirectoryName(LogPath);
                    if (!Directory.Exists(dir)) Directory.CreateDirectory(dir);
                    try
                    {
                        if (File.Exists(LogPath) && (new FileInfo(LogPath)).Length > 524288)
                        {
                            string prev = LogPath + ".prev";
                            if (File.Exists(prev)) File.Delete(prev);
                            File.Move(LogPath, prev);
                        }
                    }
                    catch { }
                    string line = "[" + DateTime.Now.ToString("yyyy-MM-dd HH:mm:ss") + "] " + msg + Environment.NewLine;
                    File.AppendAllText(LogPath, line, new UTF8Encoding(false));
                }
                catch { }
            }
        }

        private static bool IsControlPortListening()
        {
            TcpClient tcp = null;
            IAsyncResult iar = null;
            try
            {
                tcp = new TcpClient();
                iar = tcp.BeginConnect("127.0.0.1", 10810, null, null);
                if (iar.AsyncWaitHandle.WaitOne(200))
                {
                    tcp.EndConnect(iar);
                    return true;
                }
            }
            catch { }
            finally
            {
                if (iar != null) { try { iar.AsyncWaitHandle.Close(); } catch { } }
                if (tcp != null) { try { tcp.Close(); } catch { } }
            }
            return false;
        }

        private void SupervisorLoop()
        {
            WriteSvcLog("Service supervisor started.");
            while (!_stopping)
            {
                try
                {
                    if (!File.Exists(DaemonScript))
                    {
                        WriteSvcLog("run-vpn.ps1 not found, retrying in 3s...");
                        for (int i = 0; i < 6 && !_stopping; i++) Thread.Sleep(500);
                        continue;
                    }

                    if (IsControlPortListening())
                    {
                        for (int i = 0; i < 4 && !_stopping; i++) Thread.Sleep(500);
                        continue;
                    }

                    ProcessStartInfo psi = new ProcessStartInfo();
                    psi.FileName = PsExe;
                    psi.Arguments = "-NoProfile -NonInteractive -WindowStyle Hidden -ExecutionPolicy Bypass -File \"" + DaemonScript + "\"";
                    psi.WorkingDirectory = BaseDir;
                    psi.UseShellExecute = false;
                    psi.CreateNoWindow = true;

                    Process p = Process.Start(psi);
                    if (p == null)
                    {
                        WriteSvcLog("Failed to start powershell.exe daemon.");
                        for (int i = 0; i < 6 && !_stopping; i++) Thread.Sleep(500);
                        continue;
                    }

                    int pid = -1;
                    try { pid = p.Id; } catch { }
                    lock (_procLock)
                    {
                        if (_stopping)
                        {
                            try { p.Kill(); } catch { }
                            try { p.Dispose(); } catch { }
                            break;
                        }
                        _child = p;
                    }
                    WriteSvcLog("Launched run-vpn.ps1 PID=" + pid);

                    try
                    {
                        while (!_stopping && !p.HasExited)
                        {
                            p.WaitForExit(500);
                        }
                    }
                    catch (ObjectDisposedException) { }
                    catch (InvalidOperationException) { }

                    bool ownedBySupervisor = false;
                    lock (_procLock)
                    {
                        if (!_stopping && object.ReferenceEquals(_child, p))
                        {
                            _child = null;
                            ownedBySupervisor = true;
                        }
                    }

                    if (ownedBySupervisor)
                    {
                        int code = -1;
                        try { if (p.HasExited) code = p.ExitCode; } catch { }
                        try { p.Dispose(); } catch { }
                        WriteSvcLog("Daemon exited unexpectedly (code=" + code + "), restarting in 3s...");
                        for (int i = 0; i < 6 && !_stopping; i++) Thread.Sleep(500);
                    }
                }
                catch (Exception ex)
                {
                    WriteSvcLog("Supervisor error: " + ex.Message);
                    for (int i = 0; i < 6 && !_stopping; i++) Thread.Sleep(500);
                }
            }
            WriteSvcLog("Service supervisor exited.");
        }

        private void StopDaemonCleanly()
        {
            if (Interlocked.Exchange(ref _stopInitiated, 1) != 0) return;
            _stopping = true;
            WriteSvcLog("Stopping daemon cleanly...");

            bool disableOk = false;
            try
            {
                if (IsControlPortListening() && File.Exists(TokenPath))
                {
                    string tok = File.ReadAllText(TokenPath, Encoding.UTF8).Trim();
                    HttpWebRequest req = (HttpWebRequest)WebRequest.Create("http://127.0.0.1:10810/vpn/disable");
                    req.Method = "POST";
                    req.Proxy = null;
                    req.Timeout = 10000;
                    req.ReadWriteTimeout = 10000;
                    req.ContentLength = 0;
                    if (!string.IsNullOrEmpty(tok))
                    {
                        req.Headers["X-UnityMesh-Token"] = tok;
                    }
                    using (WebResponse resp = req.GetResponse()) { disableOk = true; }
                }
            }
            catch (WebException wex)
            {
                try { if (wex.Response != null) wex.Response.Close(); } catch { }
                WriteSvcLog("POST /vpn/disable failed: " + wex.Message);
            }
            catch (Exception ex)
            {
                WriteSvcLog("POST /vpn/disable error: " + ex.Message);
            }

            bool forcedKill = false;
            Process p = null;
            lock (_procLock) { p = _child; _child = null; }
            if (p != null)
            {
                try
                {
                    if (!p.HasExited)
                    {
                        int waitMs = disableOk ? 8000 : 2000;
                        if (!p.WaitForExit(waitMs))
                        {
                            forcedKill = true;
                            p.Kill();
                            p.WaitForExit(3000);
                        }
                    }
                }
                catch { }
            }

            try
            {
                if (_worker != null && _worker.IsAlive) _worker.Join(5000);
            }
            catch { }

            if (p != null)
            {
                try { p.Dispose(); } catch { }
            }

            string binPrefix = (BaseDir + @"\bin\").ToLowerInvariant();
            foreach (string procName in new string[] { "xray", "sing-box" })
            {
                try
                {
                    Process[] list = Process.GetProcessesByName(procName);
                    for (int i = 0; i < list.Length; i++)
                    {
                        Process proc = list[i];
                        try
                        {
                            string path = "";
                            if (proc.MainModule != null) path = proc.MainModule.FileName;
                            if (!string.IsNullOrEmpty(path) && path.ToLowerInvariant().StartsWith(binPrefix))
                            {
                                proc.Kill();
                                proc.WaitForExit(1500);
                            }
                        }
                        catch { }
                        finally { try { proc.Dispose(); } catch { } }
                    }
                }
                catch { }
            }

            if (!disableOk || forcedKill)
            {
                WriteSvcLog("Running emergency NRPT cleanup (disableOk=" + disableOk + ", forcedKill=" + forcedKill + ")...");
                try
                {
                    const string nrptKeyPath = @"SYSTEM\CurrentControlSet\Services\Dnscache\Parameters\DnsPolicyConfig";
                    using (RegistryKey nrptKey = Registry.LocalMachine.OpenSubKey(nrptKeyPath, true))
                    {
                        if (nrptKey != null)
                        {
                            string[] subNames = nrptKey.GetSubKeyNames();
                            for (int i = 0; i < subNames.Length; i++)
                            {
                                string subName = subNames[i];
                                bool shouldDelete = false;
                                try
                                {
                                    using (RegistryKey sub = nrptKey.OpenSubKey(subName, false))
                                    {
                                        if (sub != null)
                                        {
                                            object commentObj = sub.GetValue("Comment");
                                            if (commentObj != null && string.Equals(commentObj.ToString(), "UnityMeshDiscord", StringComparison.Ordinal))
                                            {
                                                shouldDelete = true;
                                            }
                                        }
                                    }
                                    if (shouldDelete)
                                    {
                                        nrptKey.DeleteSubKeyTree(subName);
                                        WriteSvcLog("Emergency NRPT cleanup removed subkey: " + subName);
                                    }
                                }
                                catch { }
                            }
                        }
                    }
                }
                catch (Exception ex)
                {
                    WriteSvcLog("Emergency NRPT registry cleanup error: " + ex.Message);
                }

                try
                {
                    ProcessStartInfo dnsPsi = new ProcessStartInfo();
                    dnsPsi.FileName = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.System), "ipconfig.exe");
                    dnsPsi.Arguments = "/flushdns";
                    dnsPsi.UseShellExecute = false;
                    dnsPsi.CreateNoWindow = true;
                    using (Process dnsProc = Process.Start(dnsPsi))
                    {
                        if (dnsProc != null)
                        {
                            dnsProc.WaitForExit(3000);
                        }
                    }
                }
                catch (Exception ex)
                {
                    WriteSvcLog("Emergency ipconfig /flushdns error: " + ex.Message);
                }
            }
        }

        protected override void OnStart(string[] args)
        {
            _stopping = false;
            Interlocked.Exchange(ref _stopInitiated, 0);
            _worker = new Thread(new ThreadStart(SupervisorLoop));
            _worker.IsBackground = true;
            _worker.Start();
        }

        protected override void OnStop()
        {
            try { RequestAdditionalTime(30000); } catch { }
            StopDaemonCleanly();
        }

        protected override void OnShutdown()
        {
            try { RequestAdditionalTime(30000); } catch { }
            StopDaemonCleanly();
        }

        public static int Main(string[] args)
        {
            if (args != null && args.Length > 0 && string.Equals(args[0], "--version", StringComparison.OrdinalIgnoreCase))
            {
                Console.WriteLine("UnityMeshService 2.5.0");
                return 0;
            }
            ServiceBase.Run(new UnityMeshSvc());
            return 0;
        }
    }
}
