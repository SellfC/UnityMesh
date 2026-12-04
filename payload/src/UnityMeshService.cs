using System;
using System.Diagnostics;
using System.IO;
using System.Net;
using System.Net.Sockets;
using System.ServiceProcess;
using System.Text;
using System.Threading;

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
        private Thread _worker;
        private Process _child;
        private readonly object _procLock = new object();

        public UnityMeshSvc()
        {
            this.ServiceName = "UnityMeshVPN";
            this.CanStop = true;
            this.CanShutdown = true;
            this.AutoLog = false;
        }

        private static void WriteSvcLog(string msg)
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

        private static bool IsControlPortListening()
        {
            TcpClient tcp = null;
            try
            {
                tcp = new TcpClient();
                IAsyncResult iar = tcp.BeginConnect("127.0.0.1", 10810, null, null);
                if (iar.AsyncWaitHandle.WaitOne(200))
                {
                    tcp.EndConnect(iar);
                    return true;
                }
            }
            catch { }
            finally
            {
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

                    lock (_procLock) { _child = p; }
                    WriteSvcLog("Launched run-vpn.ps1 PID=" + p.Id);

                    while (!_stopping && !p.HasExited)
                    {
                        p.WaitForExit(500);
                    }

                    int code = -1;
                    try { if (p.HasExited) code = p.ExitCode; } catch { }
                    lock (_procLock)
                    {
                        if (object.ReferenceEquals(_child, p)) _child = null;
                    }
                    try { p.Dispose(); } catch { }

                    if (!_stopping)
                    {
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
            _stopping = true;
            WriteSvcLog("Stopping daemon cleanly...");

            try
            {
                if (IsControlPortListening() && File.Exists(TokenPath))
                {
                    string tok = File.ReadAllText(TokenPath, Encoding.UTF8).Trim();
                    HttpWebRequest req = (HttpWebRequest)WebRequest.Create("http://127.0.0.1:10810/vpn/disable");
                    req.Method = "POST";
                    req.Proxy = null;
                    req.Timeout = 2500;
                    req.ReadWriteTimeout = 2500;
                    req.ContentLength = 0;
                    if (!string.IsNullOrEmpty(tok))
                    {
                        req.Headers["X-UnityMesh-Token"] = tok;
                    }
                    using (WebResponse resp = req.GetResponse()) { }
                }
            }
            catch { }

            Process p = null;
            lock (_procLock) { p = _child; _child = null; }
            if (p != null)
            {
                try
                {
                    if (!p.HasExited)
                    {
                        p.Kill();
                        p.WaitForExit(3000);
                    }
                }
                catch { }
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
        }

        protected override void OnStart(string[] args)
        {
            _stopping = false;
            _worker = new Thread(new ThreadStart(SupervisorLoop));
            _worker.IsBackground = true;
            _worker.Start();
        }

        protected override void OnStop()
        {
            StopDaemonCleanly();
        }

        protected override void OnShutdown()
        {
            StopDaemonCleanly();
        }

        public static int Main(string[] args)
        {
            if (args != null && args.Length > 0 && string.Equals(args[0], "--version", StringComparison.OrdinalIgnoreCase))
            {
                Console.WriteLine("UnityMeshService 2.4.0");
                return 0;
            }
            ServiceBase.Run(new UnityMeshSvc());
            return 0;
        }
    }
}
