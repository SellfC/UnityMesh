using System;
using System.Collections;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Globalization;
using System.IO;
using System.Net;
using System.Net.Sockets;
using System.Runtime.InteropServices;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading;
using System.Threading.Tasks;
using System.Web.Script.Serialization;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Markup;
using System.Windows.Media;
using System.Windows.Media.Animation;
using System.Windows.Shapes;
using System.Windows.Threading;
using Microsoft.Win32;

using WpfApplication = System.Windows.Application;
using WpfBrush = System.Windows.Media.Brush;
using WpfBrushes = System.Windows.Media.Brushes;
using WpfColor = System.Windows.Media.Color;
using WpfColors = System.Windows.Media.Colors;
using WpfCheckBox = System.Windows.Controls.CheckBox;
using WpfButton = System.Windows.Controls.Button;
using WpfPath = System.Windows.Shapes.Path;
using WpfOrientation = System.Windows.Controls.Orientation;
using WpfHorizontalAlignment = System.Windows.HorizontalAlignment;
using WpfTextBox = System.Windows.Controls.TextBox;
using WpfComboBox = System.Windows.Controls.ComboBox;
using WinForms = System.Windows.Forms;

namespace UnityMeshVPNApp
{
    public partial class MainWindow : Window
    {
        private void PowerButton_Click(object sender, RoutedEventArgs e)
        {
            if (_exiting || _allowClose || _actionInFlight || _lastStatus == null || !_lastStatus.Online) return;
            if (_lastStatus.VpnEnabled)
            {
                RunActionPost("/vpn/off", null, "Отключение...", "Останавливаем Xray, Sing-Box, NRPT и прокси-политики");
            }
            else if (_lastStatus.SubscriptionsCount == 0 && _lastStatus.TotalNodes == 0)
            {
                _diagText.Text = "Сначала добавьте подписку VPN";
                _diagText.Foreground = BrushFromHex("#C2A679");
                SubsBtn_Click(this, new RoutedEventArgs());
            }
            else
            {
                RunActionPost("/vpn/on", null, "Подключение...", "Подбираем рабочий сервер из подписки...");
            }
        }

        private void ToggleVpnFromMenu()
        {
            if (_exiting || _allowClose) return;
            PowerButton_Click(this, new RoutedEventArgs());
        }

        private void ToggleVpnFromTrayOrHotkey()
        {
            if (_exiting || _allowClose || _actionInFlight || _lastStatus == null || !_lastStatus.Online) return;
            if (!IsWindowActivelyShown() && _trayIcon != null)
            {
                string tip = _lastStatus.VpnEnabled ? "Выключаем UnityMesh VPN..." : "Подключаем UnityMesh VPN...";
                _trayIcon.ShowBalloonTip(1500, "UnityMesh VPN", tip, WinForms.ToolTipIcon.Info);
            }
            PowerButton_Click(this, new RoutedEventArgs());
        }

        private void TriggerReconnect()
        {
            if (_exiting || _allowClose || _actionInFlight || _lastStatus == null || !_lastStatus.Online) return;
            RunActionPost("/vpn/reconnect", null, "Переключение канала...", "Ищем лучший рабочий канал...");
        }

        private void ReconnectBtn_Click(object sender, RoutedEventArgs e)
        {
            TriggerReconnect();
        }

        private void RepairBtn_Click(object sender, RoutedEventArgs e)
        {
            if (_exiting || _allowClose || _lastStatus == null || !_lastStatus.Online || _actionInFlight) return;
            RunActionPost("/service/repair", null, "Восстановление...", "Сбрасываем NRPT/DNS, политики и перезапускаем службу");
        }

        private static string BuildInlineUninstallFallbackScript()
        {
            StringBuilder sb = new StringBuilder();
            sb.AppendLine("param([switch]$PauseOnEnd)");
            sb.AppendLine("$ErrorActionPreference = 'Continue'");
            sb.AppendLine("try { [Console]::OutputEncoding = [System.Text.Encoding]::UTF8; $OutputEncoding = [System.Text.Encoding]::UTF8 } catch {}");
            sb.AppendLine("$base = 'C:\\Users\\Public\\Documents\\UnityMeshVPN'");
            sb.AppendLine("$utf8NoBom = New-Object System.Text.UTF8Encoding($false)");
            sb.AppendLine("Get-Process -Name 'UnityMeshVPN' -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue");
            sb.AppendLine("$svc = Get-Service -Name 'UnityMeshVPN' -ErrorAction SilentlyContinue");
            sb.AppendLine("if ($svc) { if ($svc.Status -ne 'Stopped') { Stop-Service -Name 'UnityMeshVPN' -Force -ErrorAction SilentlyContinue; try { $svc.WaitForStatus('Stopped', [TimeSpan]::FromSeconds(8)) } catch {} }; & sc.exe delete UnityMeshVPN | Out-Null }");
            sb.AppendLine("$t = Get-ScheduledTask -TaskName 'UnityMeshVPN' -ErrorAction SilentlyContinue");
            sb.AppendLine("if ($t) { Stop-ScheduledTask -TaskName 'UnityMeshVPN' -ErrorAction SilentlyContinue; Unregister-ScheduledTask -TaskName 'UnityMeshVPN' -Confirm:$false -ErrorAction SilentlyContinue }");
            sb.AppendLine("Get-CimInstance Win32_Process -ErrorAction SilentlyContinue | Where-Object { $_.ExecutablePath -eq \"$base\\UnityMeshService.exe\" -or $_.ExecutablePath -eq \"$base\\UnityMeshVPN.exe\" -or $_.ExecutablePath -eq \"$base\\bin\\xray.exe\" -or $_.ExecutablePath -eq \"$base\\bin\\sing-box.exe\" -or ($_.Name -eq 'powershell.exe' -and $_.CommandLine -and ($_.CommandLine -match 'UnityMeshVPN\\\\(run-vpn|logs\\\\geodata-worker)\\.ps1')) } | ForEach-Object { if ($_.ProcessId -ne $PID) { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue } }");
            sb.AppendLine("foreach ($pn in @('UnityMeshService','xray','sing-box')) { Get-Process -Name $pn -ErrorAction SilentlyContinue | Where-Object { $_.Path -and $_.Path -like \"$base\\*\" } | Stop-Process -Force -ErrorAction SilentlyContinue }");
            sb.AppendLine("Get-DnsClientNrptRule -ErrorAction SilentlyContinue | Where-Object { $_.Comment -eq 'UnityMeshDiscord' } | Remove-DnsClientNrptRule -Force -ErrorAction SilentlyContinue");
            sb.AppendLine("foreach ($pk in @('HKLM:\\SOFTWARE\\Policies\\Microsoft\\Edge','HKLM:\\SOFTWARE\\Policies\\Google\\Chrome','HKLM:\\SOFTWARE\\Policies\\BraveSoftware\\Brave','HKLM:\\SOFTWARE\\Policies\\Vivaldi','HKLM:\\SOFTWARE\\Policies\\Chromium')) {");
            sb.AppendLine("  $o = Get-ItemProperty -Path $pk -Name 'ProxySettings' -ErrorAction SilentlyContinue");
            sb.AppendLine("  $r1 = Get-ItemProperty -Path $pk -Name 'WebRtcIPHandling' -ErrorAction SilentlyContinue");
            sb.AppendLine("  $r2 = Get-ItemProperty -Path $pk -Name 'WebRtcLocalhostIpHandling' -ErrorAction SilentlyContinue");
            sb.AppendLine("  $d1 = Get-ItemProperty -Path $pk -Name 'DnsOverHttpsMode' -ErrorAction SilentlyContinue");
            sb.AppendLine("  $isP = ($o -and ([string]$o.ProxySettings -match '127\\.0\\.0\\.1:108\\d\\d'))");
            sb.AppendLine("  $isR = (($d1 -and [string]$d1.DnsOverHttpsMode -eq 'off') -and (($r1 -and [string]$r1.WebRtcIPHandling -eq 'disable_non_proxied_udp') -or ($r2 -and [string]$r2.WebRtcLocalhostIpHandling -eq 'disable_non_proxied_udp')))");
            sb.AppendLine("  if ($isP -or $isR) { if ($isP) { Remove-ItemProperty -Path $pk -Name 'ProxySettings' -ErrorAction SilentlyContinue }; Remove-ItemProperty -Path $pk -Name 'WebRtcIPHandling','WebRtcLocalhostIpHandling','DnsOverHttpsMode' -ErrorAction SilentlyContinue }");
            sb.AppendLine("}");
            sb.AppendLine("$wvKey = 'HKLM:\\SOFTWARE\\Policies\\Microsoft\\Edge\\WebView2\\AdditionalBrowserArguments'");
            sb.AppendLine("if (Test-Path -LiteralPath $wvKey) { $wv = Get-Item -LiteralPath $wvKey -ErrorAction SilentlyContinue; if ($wv) { foreach ($pn in @($wv.GetValueNames())) { if (-not [string]::IsNullOrWhiteSpace($pn)) { $wvVal = [string]$wv.GetValue($pn); if ($wvVal -match '127\\.0\\.0\\.1:10[89]\\d\\d') { Remove-ItemProperty -LiteralPath $wvKey -Name $pn -ErrorAction SilentlyContinue } } } } }");
            sb.AppendLine("try {");
            sb.AppendLine("  $wsh = New-Object -ComObject WScript.Shell");
            sb.AppendLine("  $scDirs = @('C:\\Users\\Public\\Desktop','C:\\ProgramData\\Microsoft\\Windows\\Start Menu\\Programs')");
            sb.AppendLine("  Get-ChildItem 'C:\\Users' -Directory -ErrorAction SilentlyContinue | ForEach-Object { $u = $_.FullName; $scDirs += \"$u\\Desktop\"; $scDirs += \"$u\\AppData\\Roaming\\Microsoft\\Windows\\Start Menu\\Programs\"; $scDirs += \"$u\\AppData\\Roaming\\Microsoft\\Internet Explorer\\Quick Launch\\User Pinned\\TaskBar\" }");
            sb.AppendLine("  foreach ($sd in $scDirs) { if (-not (Test-Path -LiteralPath $sd)) { continue }; Get-ChildItem -Path $sd -Filter '*.lnk' -Recurse -ErrorAction SilentlyContinue | ForEach-Object { try { $sc = $wsh.CreateShortcut($_.FullName); $m = [regex]::Match([string]$sc.Arguments, '^--launch-proxy\\s+\\d+\\s+\\d+\\s+\"([^\"]+)\"(?:\\s+(.*))?$'); if ([string]$sc.TargetPath -match '(?i)\\\\UnityMeshVPN\\.exe$' -and $m.Success) { $origExe = $m.Groups[1].Value.Trim().Trim('\"'); $origArgs = $m.Groups[2].Value.Trim(); $sc.TargetPath = $origExe; $sc.Arguments = $origArgs; $wDir = [System.IO.Path]::GetDirectoryName($origExe); if (-not [string]::IsNullOrWhiteSpace($wDir)) { $sc.WorkingDirectory = $wDir }; if (Test-Path -LiteralPath $origExe) { $sc.IconLocation = \"$origExe,0\" }; $sc.Save() } elseif ([string]$sc.Arguments -match '--proxy-server=\"socks5://127\\.0\\.0\\.1:108\\d\\d\"|--proxy-pac-url=\"http://127\\.0\\.0\\.1:10810/pac/[^\"]*\"') { $cl = [regex]::Replace([string]$sc.Arguments, '--proxy-pac-url=\"http://127\\.0\\.0\\.1:10810/pac/[^\"]*\"\\s*', ''); $cl = [regex]::Replace($cl, '--proxy-server=\"socks5://127\\.0\\.0\\.1:108\\d\\d\"\\s*', ''); $cl = [regex]::Replace($cl, '--proxy-bypass-list=\"[^\"]*(?:\"|$)\\s*', ''); $cl = [regex]::Replace($cl, '--force-webrtc-ip-handling-policy=\\S+\\s*', ''); $sc.Arguments = $cl.Trim(); $sc.Save() } } catch {} } }");
            sb.AppendLine("} catch {}");
            sb.AppendLine("Get-ChildItem 'C:\\Users' -Directory -ErrorAction SilentlyContinue | ForEach-Object {");
            sb.AppendLine("  $u = $_.FullName");
            sb.AppendLine("  foreach ($gRoot in @(\"$u\\AppData\\Roaming\\zen\\Profiles\",\"$u\\AppData\\Roaming\\Mozilla\\Firefox\\Profiles\",\"$u\\AppData\\Roaming\\librewolf\\Profiles\",\"$u\\AppData\\Roaming\\Waterfox\\Profiles\",\"$u\\AppData\\Roaming\\Floorp\\Profiles\")) {");
            sb.AppendLine("    Get-ChildItem \"$gRoot\\*\\user.js\" -ErrorAction SilentlyContinue | ForEach-Object { try { $rawJs = [System.IO.File]::ReadAllText($_.FullName, $utf8NoBom); if ($rawJs -and $rawJs.Contains('// --- UnityMeshVPN Start ---')) { $cl = [regex]::Replace($rawJs, '(?s)(\\r?\\n)?// --- UnityMeshVPN Start ---.*?// --- UnityMeshVPN End ---(\\r?\\n)?', { param($m); if ($m.Groups[1].Success -and $m.Groups[2].Success) { return $m.Groups[1].Value }; if ((-not $m.Groups[1].Success) -and $m.Groups[2].Success -and $m.Index -gt 0 -and ($m.Index + $m.Length) -lt $rawJs.Length) { return $m.Groups[2].Value }; return '' }); if ([string]::IsNullOrWhiteSpace($cl)) { Remove-Item -LiteralPath $_.FullName -Force -ErrorAction SilentlyContinue } else { [System.IO.File]::WriteAllText($_.FullName, $cl, $utf8NoBom) } } elseif ($rawJs -and ($rawJs -match 'UnityMeshVPN|network\\.proxy\\.socks_port.*10808')) { $lines = @(Get-Content -LiteralPath $_.FullName -Encoding UTF8 -ErrorAction SilentlyContinue); $kept = @($lines | Where-Object { $_ -notmatch '^// UnityMeshVPN:' -and $_ -notmatch '^user_pref\\(\"network\\.proxy\\.' }); if ($kept.Count -eq 0) { Remove-Item -LiteralPath $_.FullName -Force -ErrorAction SilentlyContinue } else { [System.IO.File]::WriteAllLines($_.FullName, [string[]]$kept, $utf8NoBom) } } } catch {} }");
            sb.AppendLine("    Get-ChildItem \"$gRoot\\*\\prefs.js\" -ErrorAction SilentlyContinue | ForEach-Object { try { $rawPr = [System.IO.File]::ReadAllText($_.FullName, $utf8NoBom); if ($rawPr -and ($rawPr -match 'network\\.proxy\\.socks\",\\s*\"127\\.0\\.0\\.1\"') -and ($rawPr -match 'network\\.proxy\\.socks_port\",\\s*108\\d\\d')) { $pLines = @(Get-Content -LiteralPath $_.FullName -Encoding UTF8 -ErrorAction SilentlyContinue); $pKept = @($pLines | Where-Object { $_ -notmatch '^user_pref\\(\"network\\.proxy\\.(type|socks|socks_port|socks_version|socks_remote_dns|no_proxies_on)\"' -and $_ -notmatch '^user_pref\\(\"media\\.peerconnection\\.ice\\.(default_address_only|no_host|proxy_only_if_behind_proxy)\"' -and $_ -notmatch '^user_pref\\(\"network\\.trr\\.mode\"' }); if ($pKept.Count -ne $pLines.Count) { [System.IO.File]::WriteAllLines($_.FullName, [string[]]$pKept, $utf8NoBom) } } } catch {} }");
            sb.AppendLine("  }");
            sb.AppendLine("  $spPaths = @(\"$u\\AppData\\Roaming\\Spotify\\prefs\")");
            sb.AppendLine("  Get-ChildItem \"$u\\AppData\\Local\\Packages\\SpotifyAB.SpotifyMusic_*\\LocalState\\Spotify\\prefs\" -ErrorAction SilentlyContinue | ForEach-Object { $spPaths += $_.FullName }");
            sb.AppendLine("  foreach ($sp in $spPaths) { if (Test-Path -LiteralPath $sp) { try { $lines = @(Get-Content -LiteralPath $sp -Encoding UTF8 -ErrorAction SilentlyContinue); $filt = @($lines | Where-Object { $_ -notmatch '^network\\.proxy\\.(mode|addr|type)=.*(10808|10811)' -and $_ -notmatch '^network\\.proxy\\.mode=4$' }); if ($filt.Count -ne $lines.Count) { [System.IO.File]::WriteAllLines($sp, [string[]]$filt, $utf8NoBom) } } catch {} } }");
            sb.AppendLine("  foreach ($lnk in @(\"$u\\Desktop\\UnityMesh VPN.lnk\",\"$u\\AppData\\Roaming\\Microsoft\\Windows\\Start Menu\\Programs\\UnityMesh VPN.lnk\",\"$u\\AppData\\Roaming\\Microsoft\\Windows\\Start Menu\\Programs\\Обновить UnityMesh VPN.lnk\",\"$u\\AppData\\Roaming\\Microsoft\\Windows\\Start Menu\\Programs\\Удалить UnityMesh VPN.lnk\")) { if (Test-Path -LiteralPath $lnk) { Remove-Item -LiteralPath $lnk -Force -ErrorAction SilentlyContinue } }");
            sb.AppendLine("  foreach ($ud in @(\"$u\\AppData\\Local\\UnityMeshVPN-Updater\", \"$u\\AppData\\Local\\UnityMeshVPN-Setup\")) { if (Test-Path -LiteralPath $ud) { Remove-Item -LiteralPath $ud -Recurse -Force -ErrorAction SilentlyContinue } }");
            sb.AppendLine("}");
            sb.AppendLine("Remove-Item -LiteralPath 'HKLM:\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\UnityMeshVPN' -Recurse -Force -ErrorAction SilentlyContinue");
            sb.AppendLine("Remove-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Run' -Name 'UnityMeshVPN' -ErrorAction SilentlyContinue");
            sb.AppendLine("Remove-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run' -Name 'UnityMeshVPN' -ErrorAction SilentlyContinue");
            sb.AppendLine("if (Test-Path -LiteralPath $base) { Start-Sleep -Milliseconds 400; Remove-Item -LiteralPath $base -Recurse -Force -ErrorAction SilentlyContinue }");
            sb.AppendLine("ipconfig /flushdns | Out-Null");
            sb.AppendLine("Write-Output 'UnityMeshVPN uninstalled cleanly.'");
            sb.AppendLine("if ($PSCommandPath -and (Test-Path -LiteralPath $PSCommandPath)) { try { [System.IO.File]::Delete($PSCommandPath) } catch { Remove-Item -LiteralPath $PSCommandPath -Force -ErrorAction SilentlyContinue } }");
            sb.AppendLine("if ($PauseOnEnd) { Write-Host 'Готово! Нажмите Enter для закрытия...'; try { [void](Read-Host) } catch { Start-Sleep -Seconds 3 } }");
            return sb.ToString();
        }

        private static bool LaunchFullUninstallElevated(out string errorMsg)
        {
            errorMsg = "";
            string tmpPs1 = "";
            try
            {
                try
                {
                    using (RegistryKey rk = Registry.CurrentUser.OpenSubKey(RunRegSubkey, true))
                    {
                        if (rk != null) rk.DeleteValue("UnityMeshVPN", false);
                    }
                    using (RegistryKey sk = Registry.CurrentUser.OpenSubKey(StartupApprovedRunSubkey, true))
                    {
                        if (sk != null) sk.DeleteValue("UnityMeshVPN", false);
                    }
                }
                catch { }

                string src = null;
                string[] cands = new string[]
                {
                    BaseDir + @"\uninstall-admin.ps1",
                    System.IO.Path.Combine(AppDomain.CurrentDomain.BaseDirectory, "uninstall-admin.ps1")
                };
                foreach (string c in cands)
                {
                    if (!string.IsNullOrEmpty(c) && File.Exists(c))
                    {
                        src = c;
                        break;
                    }
                }

                string tempDir = System.IO.Path.GetTempPath();
                tmpPs1 = System.IO.Path.Combine(tempDir, "UnityMeshVPN-Uninstall-" + Guid.NewGuid().ToString("N") + ".ps1");
                if (!string.IsNullOrEmpty(src))
                {
                    File.Copy(src, tmpPs1, true);
                }
                else
                {
                    File.WriteAllText(tmpPs1, BuildInlineUninstallFallbackScript(), new UTF8Encoding(true));
                }

                ProcessStartInfo psi = new ProcessStartInfo();
                psi.FileName = "powershell.exe";
                psi.Arguments = "-NoProfile -ExecutionPolicy Bypass -File \"" + tmpPs1 + "\" -PauseOnEnd";
                psi.WorkingDirectory = tempDir;
                psi.Verb = "runas";
                psi.UseShellExecute = true;
                using (Process p = Process.Start(psi)) { }
                return true;
            }
            catch (System.ComponentModel.Win32Exception wex)
            {
                if (!string.IsNullOrEmpty(tmpPs1) && File.Exists(tmpPs1))
                {
                    try { File.Delete(tmpPs1); } catch { }
                }
                errorMsg = (wex.NativeErrorCode == 1223) ? "Удаление отменено (UAC)" : wex.Message;
                return false;
            }
            catch (Exception ex)
            {
                if (!string.IsNullOrEmpty(tmpPs1) && File.Exists(tmpPs1))
                {
                    try { File.Delete(tmpPs1); } catch { }
                }
                errorMsg = ex.Message;
                return false;
            }
        }

        private void UninstallBtn_Click(object sender, RoutedEventArgs e)
        {
            System.Windows.MessageBoxResult confirm = System.Windows.MessageBox.Show(
                this,
                "Полностью удалить UnityMesh VPN, службу SYSTEM, Wintun, правила NRPT, прокси браузеров, Spotify и данные обновлятора?",
                "Полное удаление UnityMesh VPN",
                System.Windows.MessageBoxButton.YesNo,
                System.Windows.MessageBoxImage.Warning,
                System.Windows.MessageBoxResult.No);
            if (confirm != System.Windows.MessageBoxResult.Yes) return;

            string errMsg;
            if (LaunchFullUninstallElevated(out errMsg))
            {
                CleanupTray();
                WpfApplication.Current.Shutdown();
            }
            else
            {
                _diagText.Text = "Не удалось запустить удаление: " + errMsg;
                _diagText.Foreground = BrushFromHex("#D4A19C");
            }
        }

        private void DiagBtn_Click(object sender, RoutedEventArgs e)
        {
            _diagBtn.IsEnabled = false;
            _diagText.Text = "Измеряем прямой IP, VPN IP и пинг...";
            _diagText.Foreground = BrushFromHex("#C2A679");
            int seq = Interlocked.Increment(ref _diagSeq);
            string diagHost = _vpnServerHost;
            int diagPort = (_lastStatus != null && _lastStatus.ActivePort > 0) ? _lastStatus.ActivePort : _vpnServerPort;
            bool vpnOn = (_lastStatus != null && _lastStatus.Online && _lastStatus.VpnEnabled);
            bool fullVpn = (vpnOn && _lastStatus.FullVpn);

            Task.Factory.StartNew(delegate()
            {
                string pingStr = "--";
                string directIp = "ошибка";
                string proxyIp = "выкл";

                if (!string.IsNullOrEmpty(diagHost) && diagPort > 0)
                {
                    try
                    {
                        Stopwatch sw = Stopwatch.StartNew();
                        string cleanDiagHost = diagHost.Trim().Trim('[', ']');
                        IPAddress diagIp;
                        TcpClient tcp = null;
                        try
                        {
                            if (IPAddress.TryParse(cleanDiagHost, out diagIp))
                            {
                                tcp = new TcpClient(diagIp.AddressFamily);
                            }
                            else
                            {
                                tcp = new TcpClient();
                            }
                            IAsyncResult iar = (diagIp != null)
                                ? tcp.BeginConnect(diagIp, diagPort, null, null)
                                : tcp.BeginConnect(cleanDiagHost, diagPort, null, null);
                            try
                            {
                                if (iar.AsyncWaitHandle.WaitOne(5000))
                                {
                                    tcp.EndConnect(iar);
                                    sw.Stop();
                                    pingStr = sw.ElapsedMilliseconds + " мс";
                                }
                                else
                                {
                                    pingStr = "таймаут";
                                }
                            }
                            finally
                            {
                                try { if (iar != null && iar.AsyncWaitHandle != null) iar.AsyncWaitHandle.Close(); } catch { }
                            }
                        }
                        finally
                        {
                            if (tcp != null) { try { tcp.Close(); } catch { } }
                        }
                    }
                    catch
                    {
                        pingStr = "ошибка";
                    }
                }

                directIp = FetchIpString(null, 8000);
                if (fullVpn)
                {
                    if (directIp == "ошибка")
                    {
                        string pIp = FetchIpString("http://127.0.0.1:10813", 8000);
                        if (pIp != "ошибка" && pIp != "выкл") directIp = pIp + " (прокси)";
                    }
                    return string.Format("Весь трафик (Full VPN): {0}  \u2022  Пинг: {1}", directIp, pingStr);
                }
                if (vpnOn)
                {
                    proxyIp = FetchIpString("http://127.0.0.1:10813", 10000);
                }

                return string.Format("Игры: {0}  \u2022  VPN: {1}  \u2022  Пинг: {2}", directIp, proxyIp, pingStr);
            }).ContinueWith(delegate(Task<string> t)
            {
                this.Dispatcher.BeginInvoke(new Action(delegate()
                {
                    _diagBtn.IsEnabled = true;
                    if (seq != _diagSeq) return;
                    if (t.Exception == null)
                    {
                        _diagText.Text = t.Result;
                        _diagText.Foreground = BrushFromHex("#A8C4B2");
                    }
                    else
                    {
                        _diagText.Text = "Не удалось выполнить проверку сети";
                        _diagText.Foreground = BrushFromHex("#D4A19C");
                    }
                }));
            });
        }

        private static string FetchIpString(string httpProxyUrl, int timeoutMs)
        {
            string[] urls = new string[] { "https://api.ipify.org", "https://icanhazip.com" };
            for (int attempt = 0; attempt < 2; attempt++)
            {
                string url = urls[attempt % urls.Length];
                try
                {
                    HttpWebRequest req = (HttpWebRequest)WebRequest.Create(url);
                    req.Method = "GET";
                    req.Timeout = timeoutMs;
                    req.ReadWriteTimeout = timeoutMs;
                    req.KeepAlive = false;
                    req.UserAgent = "UnityMeshVPN/1.1";
                    if (string.IsNullOrEmpty(httpProxyUrl))
                    {
                        req.Proxy = null;
                    }
                    else
                    {
                        req.Proxy = new WebProxy(httpProxyUrl);
                    }
                    using (HttpWebResponse resp = (HttpWebResponse)req.GetResponse())
                    using (StreamReader sr = new StreamReader(resp.GetResponseStream(), Encoding.UTF8))
                    {
                        string ip = sr.ReadToEnd().Trim();
                        if (!string.IsNullOrEmpty(ip) && ip.Length <= 45)
                        {
                            return ip;
                        }
                    }
                }
                catch (WebException wex)
                {
                    if (wex.Response != null) { try { wex.Response.Close(); } catch { } }
                    if (attempt == 0)
                    {
                        Thread.Sleep(350);
                    }
                }
                catch
                {
                    if (attempt == 0)
                    {
                        Thread.Sleep(350);
                    }
                }
            }
            return "ошибка";
        }

        private void LogsBtn_Click(object sender, RoutedEventArgs e)
        {
            try { using (Process p = Process.Start("explorer.exe", LogsDir)) { } } catch { }
        }

        private static void CopyTextToClipboardSafe(string text)
        {
            if (text == null) text = "";
            try
            {
                WinForms.Clipboard.SetDataObject(text, true, 10, 35);
                return;
            }
            catch { }

            Exception lastEx = null;
            for (int attempt = 0; attempt < 12; attempt++)
            {
                if (attempt > 0) Thread.Sleep(35);
                if (!OpenClipboard(IntPtr.Zero))
                {
                    lastEx = new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
                    continue;
                }
                IntPtr hGlobal = IntPtr.Zero;
                bool transferred = false;
                try
                {
                    EmptyClipboard();
                    char[] chars = (text + "\0").ToCharArray();
                    int byteCount = chars.Length * 2;
                    hGlobal = GlobalAlloc(GMEM_MOVEABLE, (UIntPtr)(uint)byteCount);
                    if (hGlobal == IntPtr.Zero)
                    {
                        lastEx = new OutOfMemoryException("GlobalAlloc failed");
                        continue;
                    }
                    IntPtr locked = GlobalLock(hGlobal);
                    if (locked == IntPtr.Zero)
                    {
                        lastEx = new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
                        continue;
                    }
                    try
                    {
                        Marshal.Copy(chars, 0, locked, chars.Length);
                    }
                    finally
                    {
                        GlobalUnlock(hGlobal);
                    }
                    if (SetClipboardData(CF_UNICODETEXT, hGlobal) != IntPtr.Zero)
                    {
                        transferred = true;
                        return;
                    }
                    lastEx = new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
                }
                finally
                {
                    CloseClipboard();
                    if (!transferred && hGlobal != IntPtr.Zero)
                    {
                        GlobalFree(hGlobal);
                    }
                }
            }
            if (lastEx != null) throw lastEx;
            throw new InvalidOperationException("Не удалось открыть буфер обмена");
        }

        private void CopyProxyBtn_Click(object sender, RoutedEventArgs e)
        {
            if (_popoverItemsHost == null) return;
            if (_popoverVisible)
            {
                ClosePopover(false);
            }
            _popoverItemsHost.Children.Clear();

            string[,] opts = new string[,]
            {
                { "http://127.0.0.1:10813",   "HTTP (локальный порт)",  ":10813" },
                { "socks5://127.0.0.1:10808", "SOCKS5 + UDP",             ":10808" },
                { "127.0.0.1:10813",          "Адрес HTTP",               "IP:порт" },
                { "127.0.0.1:10808",          "Адрес SOCKS5",             "IP:порт" }
            };
            for (int i = 0; i < opts.GetLength(0); i++)
            {
                string val = opts[i, 0];
                string title = opts[i, 1];
                string tag = opts[i, 2];
                _popoverItemsHost.Children.Add(CreatePopoverMenuRow(
                    "\u2398",
                    title,
                    tag,
                    "#DEDAD2",
                    false,
                    delegate
                    {
                        try
                        {
                            CopyTextToClipboardSafe(val);
                            FlashButtonLabel(_copyProxyBtn, "\u2713 Скопировано", "Прокси \u25BE");
                            _diagText.Text = "Скопировано: " + val;
                            _diagText.Foreground = BrushFromHex("#A8C4B2");
                        }
                        catch (Exception ex)
                        {
                            _diagText.Text = "Не удалось скопировать: " + ex.Message;
                            _diagText.Foreground = BrushFromHex("#D4A19C");
                        }
                    }));
            }

            ShowInWindowPopover(_copyProxyBtn, true);
        }

        private void CopyReportBtn_Click(object sender, RoutedEventArgs e)
        {
            _copyReportBtn.IsEnabled = false;
            _diagText.Text = "Собираем диагностический отчёт...";
            _diagText.Foreground = BrushFromHex("#C2A679");
            DaemonStatus snapshot = _lastStatus;

            Task.Factory.StartNew(delegate()
            {
                return BuildDiagnosticReport(snapshot);
            }).ContinueWith(delegate(Task<string> t)
            {
                this.Dispatcher.BeginInvoke(new Action(delegate()
                {
                    _copyReportBtn.IsEnabled = true;
                    if (_allowClose) return;
                    if (t.Exception == null && !string.IsNullOrEmpty(t.Result))
                    {
                        try
                        {
                            CopyTextToClipboardSafe(t.Result);
                            FlashButtonLabel(_copyReportBtn, "\u2713 Скопировано", "Скопировать отчёт");
                            _diagText.Text = "Диагностический отчёт скопирован в буфер (без секретов)";
                            _diagText.Foreground = BrushFromHex("#A8C4B2");
                        }
                        catch (Exception ex)
                        {
                            _diagText.Text = "Ошибка буфера обмена: " + ex.Message;
                            _diagText.Foreground = BrushFromHex("#D4A19C");
                        }
                    }
                    else
                    {
                        _diagText.Text = "Не удалось собрать отчёт";
                        _diagText.Foreground = BrushFromHex("#D4A19C");
                    }
                }));
            });
        }

        private void SetAvailableUpdateBadge(string remoteVer)
        {
            _availableUpdateVer = string.IsNullOrEmpty(remoteVer) ? "" : remoteVer.Trim();
            bool hasUpd = !string.IsNullOrEmpty(_availableUpdateVer);

            if (_verBadge != null && _verBadgeText != null)
            {
                if (hasUpd)
                {
                    _verBadge.Visibility = Visibility.Visible;
                    _verBadge.Background = BrushFromHex("#202B25");
                    _verBadge.BorderBrush = BrushFromHex("#3B5244");
                    _verBadge.Cursor = System.Windows.Input.Cursors.Hand;
                    _verBadgeText.Text = "\u2191 v" + _availableUpdateVer;
                    _verBadgeText.Foreground = BrushFromHex("#A8C4B2");
                    _verBadge.ToolTip = "Доступна новая версия v" + _availableUpdateVer + " \u2014 нажмите для быстрого обновления";
                }
                else
                {
                    _verBadge.Visibility = string.IsNullOrEmpty(_appVersion) ? Visibility.Collapsed : Visibility.Visible;
                    _verBadge.Background = BrushFromHex("#202327");
                    _verBadge.BorderBrush = BrushFromHex("#2C3036");
                    _verBadge.Cursor = System.Windows.Input.Cursors.Arrow;
                    _verBadgeText.Text = string.IsNullOrEmpty(_appVersion) ? "" : ("v" + _appVersion);
                    _verBadgeText.Foreground = BrushFromHex("#8E9299");
                    _verBadge.ToolTip = null;
                }
            }

            if (_tabSettingsText != null)
            {
                _tabSettingsText.Text = hasUpd ? "Настройки \u2022" : "Настройки";
            }

            if (_updateBtn != null)
            {
                TextBlock btnTb = _updateBtn.Content as TextBlock;
                if (hasUpd)
                {
                    _updateBtn.Background = BrushFromHex("#202B25");
                    _updateBtn.BorderBrush = BrushFromHex("#3B5244");
                    if (btnTb != null)
                    {
                        btnTb.Text = "Обновить v" + _availableUpdateVer;
                        btnTb.Foreground = BrushFromHex("#A8C4B2");
                    }
                }
                else
                {
                    _updateBtn.Background = BrushFromHex("#202327");
                    _updateBtn.BorderBrush = BrushFromHex("#2E333B");
                    if (btnTb != null)
                    {
                        btnTb.Text = "Обновить";
                        btnTb.Foreground = BrushFromHex("#DEDAD2");
                    }
                }
            }
        }

        private string GetUpdaterPs1Path()
        {
            return File.Exists(UpdaterPs1Path)
                ? UpdaterPs1Path
                : System.IO.Path.Combine(AppDomain.CurrentDomain.BaseDirectory, "update-from-github.ps1");
        }

        private string RunUpdaterCheckSync(string updaterPs1)
        {
            string outText = "";
            try
            {
                ProcessStartInfo psi = new ProcessStartInfo();
                psi.FileName = "powershell.exe";
                psi.Arguments = "-NoProfile -ExecutionPolicy Bypass -File \"" + updaterPs1 + "\" -CheckOnly";
                psi.WorkingDirectory = System.IO.Path.GetDirectoryName(updaterPs1);
                psi.UseShellExecute = false;
                psi.CreateNoWindow = true;
                psi.RedirectStandardOutput = true;
                psi.StandardOutputEncoding = Encoding.UTF8;
                using (Process p = Process.Start(psi))
                {
                    if (p == null) return "ERROR||start_failed";
                    Task<string> readTask = Task.Factory.StartNew(delegate()
                    {
                        try { return p.StandardOutput.ReadToEnd(); } catch { return ""; }
                    });
                    if (!p.WaitForExit(35000))
                    {
                        try { p.Kill(); } catch { }
                        return "ERROR||timeout";
                    }
                    if (readTask.Wait(2000))
                    {
                        outText = readTask.Result ?? "";
                    }
                }
            }
            catch (Exception ex)
            {
                return "ERROR||" + ex.Message;
            }

            if (string.IsNullOrEmpty(outText)) return "ERROR||empty";
            string[] lines = outText.Split(new char[] { '\r', '\n' }, StringSplitOptions.RemoveEmptyEntries);
            return (lines.Length > 0) ? lines[lines.Length - 1].Trim() : "ERROR||empty";
        }

        private void StartBackgroundUpdateChecks()
        {
            _bgUpdateTimer = new DispatcherTimer();
            _bgUpdateTimer.Interval = TimeSpan.FromSeconds(4);
            _bgUpdateTimer.Tick += delegate
            {
                _bgUpdateTimer.Interval = TimeSpan.FromHours(6);
                CheckUpdateSilentlyAsync();
            };
            _bgUpdateTimer.Start();
        }

        private void CheckUpdateSilentlyAsync()
        {
            if (_allowClose || _updateCheckInFlight) return;
            string updaterPs1 = GetUpdaterPs1Path();
            if (!File.Exists(updaterPs1)) return;

            _updateCheckInFlight = true;
            if (_updateBtn != null) _updateBtn.IsEnabled = false;
            Task.Factory.StartNew(delegate()
            {
                return RunUpdaterCheckSync(updaterPs1);
            }).ContinueWith(delegate(Task<string> t)
            {
                this.Dispatcher.BeginInvoke(new Action(delegate()
                {
                    _updateCheckInFlight = false;
                    if (_updateBtn != null) _updateBtn.IsEnabled = true;
                    if (_allowClose || t.Exception != null || string.IsNullOrEmpty(t.Result)) return;
                    string[] parts = t.Result.Split('|');
                    string kind = (parts.Length > 0) ? parts[0] : "";
                    string remoteVer = (parts.Length > 2) ? parts[2] : "";
                    if (kind == "UPDATE_AVAILABLE" && !string.IsNullOrEmpty(remoteVer))
                    {
                        SetAvailableUpdateBadge(remoteVer);
                    }
                    else if (kind == "UP_TO_DATE")
                    {
                        SetAvailableUpdateBadge("");
                    }
                }));
            });
        }

        private void UpdateBtn_Click(object sender, RoutedEventArgs e)
        {
            LaunchUpdater();
        }

        private void LaunchUpdater()
        {
            if (_updateCheckInFlight || _silentUpdateInFlight) return;
            try
            {
                string updaterPs1 = GetUpdaterPs1Path();
                if (File.Exists(updaterPs1))
                {
                    if (!string.IsNullOrEmpty(_availableUpdateVer))
                    {
                        long nowTicks = DateTime.UtcNow.Ticks;
                        if ((nowTicks - _lastUpdaterLaunchTicks) < 100000000L) return;
                        _lastUpdaterLaunchTicks = nowTicks;
                        StartSilentUpdater(updaterPs1, _availableUpdateVer);
                        return;
                    }

                    _updateCheckInFlight = true;
                    _updateBtn.IsEnabled = false;
                    _diagText.Text = string.IsNullOrEmpty(_appVersion)
                        ? "Проверяем обновления на GitHub..."
                        : ("Проверяем обновления (текущая v" + _appVersion + ")...");
                    _diagText.Foreground = BrushFromHex("#C2A679");

                    Task.Factory.StartNew(delegate()
                    {
                        return RunUpdaterCheckSync(updaterPs1);
                    }).ContinueWith(delegate(Task<string> t)
                    {
                        this.Dispatcher.BeginInvoke(new Action(delegate()
                        {
                            _updateCheckInFlight = false;
                            _updateBtn.IsEnabled = true;
                            if (_allowClose) return;

                            string res = (t.Exception == null && t.Result != null) ? t.Result : "ERROR||exception";
                            string[] parts = res.Split('|');
                            string kind = (parts.Length > 0) ? parts[0] : "ERROR";
                            string localVer = (parts.Length > 1 && !string.IsNullOrEmpty(parts[1]))
                                ? parts[1]
                                : (string.IsNullOrEmpty(_appVersion) ? "0.0.0" : _appVersion);
                            string remoteVer = (parts.Length > 2) ? parts[2] : "";

                            if (kind == "UP_TO_DATE")
                            {
                                SetAvailableUpdateBadge("");
                                _diagText.Text = "Установлена актуальная версия (v" + localVer + ") \u2014 обновление не требуется";
                                _diagText.Foreground = BrushFromHex("#A8C4B2");
                                FlashButtonLabel(_updateBtn, "\u2713 Актуальна", "Обновить");
                                if (!IsWindowActivelyShown() && _trayIcon != null)
                                {
                                    _trayIcon.ShowBalloonTip(3000, "UnityMesh VPN", "Установлена актуальная версия (v" + localVer + ")", WinForms.ToolTipIcon.Info);
                                }
                            }
                            else if (kind == "UPDATE_AVAILABLE")
                            {
                                SetAvailableUpdateBadge(remoteVer);
                                StartSilentUpdater(updaterPs1, remoteVer);
                            }
                            else if (kind == "NO_TOKEN")
                            {
                                _diagText.Text = "Обновлятор не настроен \u2014 запустите UnityMeshVPN-OnlineInstall.bat один раз";
                                _diagText.Foreground = BrushFromHex("#C2A679");
                            }
                            else
                            {
                                _diagText.Text = "Не удалось проверить обновления (проверьте интернет или GitHub-токен)";
                                _diagText.Foreground = BrushFromHex("#D4A19C");
                            }
                        }));
                    });
                    return;
                }

                string localApp = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
                string updaterDir = System.IO.Path.Combine(localApp, "UnityMeshVPN-Updater");
                string updaterPath = System.IO.Path.Combine(updaterDir, "Update-UnityMeshVPN.bat");
                if (!File.Exists(updaterPath))
                {
                    _diagText.Text = "Обновлятор не найден \u2014 запустите UnityMeshVPN-OnlineInstall.bat один раз";
                    _diagText.Foreground = BrushFromHex("#C2A679");
                    return;
                }
                ProcessStartInfo psiBat = new ProcessStartInfo();
                psiBat.FileName = updaterPath;
                psiBat.WorkingDirectory = updaterDir;
                psiBat.UseShellExecute = true;
                using (Process pBat = Process.Start(psiBat)) { }
                _diagText.Text = "Запущено обновление с GitHub \u2014 подтвердите UAC в открывшемся окне";
                _diagText.Foreground = BrushFromHex("#A8C4B2");
            }
            catch (Exception ex)
            {
                _updateCheckInFlight = false;
                _updateBtn.IsEnabled = true;
                _diagText.Text = "Ошибка запуска обновления: " + ex.Message;
                _diagText.Foreground = BrushFromHex("#D4A19C");
            }
        }

        private void AnimateUpdateProgress(double targetPct)
        {
            double clamped = Math.Max(0.0, Math.Min(100.0, targetPct));
            _updateProgTarget = clamped;
            if (IsWindowActivelyShown())
            {
                _uiAnimLastStamp = Stopwatch.GetTimestamp();
                _updateProgAnimActive = true;
                HookMapRendering(true);
            }
            else
            {
                _updateProgAnimActive = false;
                _updateProgCurrent = clamped;
                if (_updateProgFillScale != null) _updateProgFillScale.ScaleX = Clamp01(clamped / 100.0);
                if (_updateProgressPctText != null) _updateProgressPctText.Text = Math.Round(clamped) + "%";
            }
        }

        private void StartSilentUpdater(string updaterPs1, string targetVer)
        {
            if (_silentUpdateInFlight) return;
            _silentUpdateInFlight = true;
            _updateBtn.IsEnabled = false;
            string hdrVer = string.IsNullOrEmpty(targetVer) ? "" : (" до v" + targetVer);
            if (_updateProgressCard != null)
            {
                _updateProgressCard.Visibility = Visibility.Visible;
                if (IsWindowActivelyShown())
                {
                    QuinticEase ease = CreateQuinticEase();
                    DoubleAnimation opAnim = new DoubleAnimation(0.0, 1.0, new Duration(TimeSpan.FromMilliseconds(220)));
                    opAnim.EasingFunction = ease;
                    _updateProgressCard.BeginAnimation(UIElement.OpacityProperty, opAnim);
                    if (_updateCardTranslate != null)
                    {
                        DoubleAnimation yAnim = new DoubleAnimation(-8.0, 0.0, new Duration(TimeSpan.FromMilliseconds(240)));
                        yAnim.EasingFunction = ease;
                        _updateCardTranslate.BeginAnimation(TranslateTransform.YProperty, yAnim);
                    }
                }
            }
            _updateProgCurrent = 0.0;
            if (_updateProgFillScale != null) _updateProgFillScale.ScaleX = 0.0;
            if (_updateProgressPctText != null) _updateProgressPctText.Text = "8%";
            AnimateUpdateProgress(8.0);
            if (_updateProgressText != null) _updateProgressText.Text = "Подготовка обновления" + hdrVer + "...";
            _diagText.Text = "Тихое обновление" + hdrVer + "...";
            _diagText.Foreground = BrushFromHex("#A8C4B2");

            Task.Factory.StartNew(delegate()
            {
                string lastErr = "";
                string doneVer = "";
                int exitCode = -1;
                try
                {
                    ProcessStartInfo psi = new ProcessStartInfo();
                    psi.FileName = "powershell.exe";
                    psi.Arguments = "-NoProfile -NonInteractive -WindowStyle Hidden -ExecutionPolicy Bypass -File \"" + updaterPs1 + "\" -Force -NoPause -Silent";
                    psi.WorkingDirectory = System.IO.Path.GetDirectoryName(updaterPs1);
                    psi.UseShellExecute = false;
                    psi.CreateNoWindow = true;
                    psi.RedirectStandardOutput = true;
                    psi.RedirectStandardError = true;
                    psi.StandardOutputEncoding = Encoding.UTF8;
                    psi.StandardErrorEncoding = Encoding.UTF8;

                    using (Process p = new Process())
                    {
                        p.StartInfo = psi;
                        p.OutputDataReceived += delegate(object s, DataReceivedEventArgs ev)
                        {
                            if (string.IsNullOrEmpty(ev.Data)) return;
                            string line = ev.Data.Trim();
                            if (line.StartsWith("UM_PROGRESS|", StringComparison.Ordinal))
                            {
                                string[] parts = line.Split(new char[] { '|' }, 3);
                                int pct = 0;
                                if (parts.Length > 1) int.TryParse(parts[1], out pct);
                                string msg = (parts.Length > 2) ? parts[2] : "Обновление...";
                                this.Dispatcher.BeginInvoke(new Action(delegate()
                                {
                                    if (_allowClose) return;
                                    AnimateUpdateProgress(pct);
                                    if (_updateProgressText != null) _updateProgressText.Text = msg;
                                    _diagText.Text = msg;
                                    _diagText.Foreground = BrushFromHex("#A8C4B2");
                                    if (pct >= 92 && _rootCard != null && IsWindowActivelyShown())
                                    {
                                        DoubleAnimation handoffOp = new DoubleAnimation(0.68, new Duration(TimeSpan.FromMilliseconds(220)));
                                        handoffOp.EasingFunction = CreateCubicEase();
                                        _rootCard.BeginAnimation(UIElement.OpacityProperty, handoffOp);
                                    }
                                }));
                            }
                            else if (line.StartsWith("UM_ERROR|", StringComparison.Ordinal))
                            {
                                lastErr = line.Substring(9).Trim();
                            }
                            else if (line.StartsWith("UM_DONE|", StringComparison.Ordinal))
                            {
                                doneVer = line.Substring(8).Trim();
                            }
                        };
                        p.ErrorDataReceived += delegate(object s, DataReceivedEventArgs ev) { };
                        p.Start();
                        p.BeginOutputReadLine();
                        p.BeginErrorReadLine();
                        if (!p.WaitForExit(180000))
                        {
                            try { p.Kill(); } catch { }
                            if (string.IsNullOrEmpty(lastErr))
                            {
                                lastErr = "Превышено время ожидания обновления (180 с)";
                            }
                            exitCode = -1;
                        }
                        else
                        {
                            p.WaitForExit();
                            exitCode = p.ExitCode;
                        }
                    }
                }
                catch (Exception ex)
                {
                    lastErr = ex.Message;
                }

                this.Dispatcher.BeginInvoke(new Action(delegate()
                {
                    _silentUpdateInFlight = false;
                    if (_rootCard != null)
                    {
                        _rootCard.BeginAnimation(UIElement.OpacityProperty, null);
                        _rootCard.Opacity = 1.0;
                    }
                    if (_allowClose) return;
                    _updateBtn.IsEnabled = true;
                    if (exitCode == 0 || !string.IsNullOrEmpty(doneVer))
                    {
                        AnimateUpdateProgress(100.0);
                        if (_updateProgressText != null) _updateProgressText.Text = "Обновлено до v" + (string.IsNullOrEmpty(doneVer) ? targetVer : doneVer);
                        SetAvailableUpdateBadge("");
                        _diagText.Text = "Обновление завершено";
                        _diagText.Foreground = BrushFromHex("#A8C4B2");
                        if (!IsWindowActivelyShown() && _trayIcon != null)
                        {
                            _trayIcon.ShowBalloonTip(3000, "UnityMesh VPN", "Обновление успешно установлено", WinForms.ToolTipIcon.Info);
                        }
                    }
                    else
                    {
                        if (_updateProgressCard != null) _updateProgressCard.Visibility = Visibility.Collapsed;
                        _diagText.Text = string.IsNullOrEmpty(lastErr) ? "Не удалось установить обновление" : ("Ошибка обновления: " + lastErr);
                        _diagText.Foreground = BrushFromHex("#D4A19C");
                    }
                }));
            });
        }

        private static string ReadLogTailSafe(string path, int maxLines)
        {
            try
            {
                if (!File.Exists(path)) return "(file not found)";
                List<string> lines = new List<string>();
                using (FileStream fs = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete))
                {
                    if (fs.Length == 0) return "(empty)";
                    bool skippedPartial = false;
                    if (fs.Length > 65536)
                    {
                        fs.Seek(-65536, SeekOrigin.End);
                        skippedPartial = true;
                    }
                    using (StreamReader sr = new StreamReader(fs, Encoding.UTF8, true))
                    {
                        if (skippedPartial) sr.ReadLine();
                        string line;
                        while ((line = sr.ReadLine()) != null)
                        {
                            lines.Add(line);
                        }
                    }
                }
                if (lines.Count == 0) return "(empty)";
                int start = Math.Max(0, lines.Count - maxLines);
                return string.Join("\r\n", lines.GetRange(start, lines.Count - start).ToArray());
            }
            catch (Exception ex)
            {
                return "(read error: " + ex.Message + ")";
            }
        }

        private static string RedactSensitiveText(string input)
        {
            if (string.IsNullOrEmpty(input)) return "";
            string s = input;
            string tok = ReadToken(false);
            if (!string.IsNullOrEmpty(tok))
            {
                s = s.Replace(tok, "<REDACTED_TOKEN>");
            }
            s = Regex.Replace(s, @"gh[pousr]_[A-Za-z0-9_]{10,}", "<REDACTED_GH_TOKEN>");
            s = Regex.Replace(s, @"github_pat_[A-Za-z0-9_]{10,}", "<REDACTED_GH_PAT>");
            s = Regex.Replace(s, @"(?i)(Bearer\s+)[A-Za-z0-9\-._~+/]+=*", "$1<REDACTED>");
            s = Regex.Replace(s, @"(?i)(X-UnityMesh-Token:\s*)\S+", "$1<REDACTED>");
            s = Regex.Replace(s, @"(?i)\b(?:vless|trojan|vmess|ss|hysteria2|hy2)://[^\s""'<>]+", "<REDACTED_PROXY_URI>");
            s = Regex.Replace(s, @"(?i)(\b(?:pbk|sid|obfs-password|password)=)[^&\s""'#]+", "$1<REDACTED>");
            s = Regex.Replace(s, @"(?i)(""(?:pass|password|publicKey|shortId|id|token)""\s*:\s*"")[^""]*("")", "$1<REDACTED>$2");
            s = Regex.Replace(s, @"\b[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}\b", "<REDACTED_UUID>");
            s = Regex.Replace(s, @"(?i)C:\\Users\\[^\\/\r\n]+\\", @"C:\Users\<USER>\");
            return s;
        }

        private string BuildDiagnosticReport(DaemonStatus st)
        {
            StringBuilder sb = new StringBuilder();
            string exeBuild = "unknown";
            try
            {
                if (File.Exists(ExePath))
                {
                    exeBuild = File.GetLastWriteTimeUtc(ExePath).ToString("yyyy-MM-dd HH:mm:ss") + " UTC";
                }
            }
            catch { }

            sb.AppendLine("=== UnityMesh VPN Diagnostic Report ===");
            sb.AppendLine("Generated: " + DateTime.Now.ToString("yyyy-MM-dd HH:mm:ss") + " (UTC " + DateTime.UtcNow.ToString("yyyy-MM-dd HH:mm:ss") + ")");
            sb.AppendLine("OS: " + Environment.OSVersion.VersionString + " (64bit=" + Environment.Is64BitOperatingSystem + ")");
            sb.AppendLine("GUI Build: " + exeBuild + " | Version: " + (string.IsNullOrEmpty(_appVersion) ? "unknown" : ("v" + _appVersion)) + " | Node: " + _nodeLabel);

            if (st != null && st.Online)
            {
                sb.AppendLine("Daemon: ONLINE | VPN=" + st.VpnEnabled + " | XrayRunning=" + st.XrayRunning + " (" + st.XrayMode + ") | SingBox=" + st.SingboxRunning);
                sb.AppendLine("Profile: active=" + st.ActiveProfile + " (" + st.ActiveProfileLabel + ", :" + st.ActivePort + ") | preferred=" + st.PreferredProfile);
                sb.AppendLine("Metrics: LatencyMs=" + st.LatencyMs + " | UptimeSec=" + st.UptimeSec + " | SocksListening=" + st.SocksListening);
                sb.AppendLine("Network: DefaultIface=" + st.DefaultRouteIface + " | TunUp=" + st.TunUp + " (metric=" + st.TunMetric + ") | NrptActive=" + st.NrptActive);
                sb.AppendLine("Options: BypassRu=" + st.BypassRu + " | FullVpn=" + st.FullVpn + " | AutostartVpn=" + st.AutostartVpn +
                    " | Subs=" + st.SubscriptionsCount + " (" + st.TotalNodes + " nodes)" +
                    " | CustomDirect=" + ((st.CustomDirectDomains != null) ? st.CustomDirectDomains.Count : 0) +
                    " | CustomProxy=" + ((st.CustomProxyDomains != null) ? st.CustomProxyDomains.Count : 0));
                if (!string.IsNullOrEmpty(st.LastErrorCode))
                {
                    sb.AppendLine("LastError: " + st.LastErrorCode + (string.IsNullOrEmpty(st.LastErrorDetail) ? "" : (" (" + st.LastErrorDetail + ")")));
                }
                if (st.Apps != null && st.Apps.Count > 0)
                {
                    sb.AppendLine("Apps (" + st.Apps.Count + "):");
                    foreach (AppEntry a in st.Apps)
                    {
                        string leaf = string.IsNullOrEmpty(a.Exe) ? "" : System.IO.Path.GetFileName(a.Exe);
                        sb.AppendLine("  - " + a.Name + " [" + a.Id + "] mode=" + a.Mode + " port=" + a.Port + " http=" + a.HttpPort + " enabled=" + a.Enabled + " exe=" + leaf);
                    }
                }
            }
            else
            {
                sb.AppendLine("Daemon: OFFLINE");
            }

            sb.AppendLine("");
            sb.AppendLine("--- daemon.log (tail 35) ---");
            sb.AppendLine(ReadLogTailSafe(System.IO.Path.Combine(LogsDir, "daemon.log"), 35));
            sb.AppendLine("");
            sb.AppendLine("--- xray.err.log (tail 15) ---");
            sb.AppendLine(ReadLogTailSafe(System.IO.Path.Combine(LogsDir, "xray.err.log"), 15));
            sb.AppendLine("");
            sb.AppendLine("--- sing-box.err.log (tail 15) ---");
            sb.AppendLine(ReadLogTailSafe(System.IO.Path.Combine(LogsDir, "sing-box.err.log"), 15));
            sb.AppendLine("");
            sb.AppendLine("--- service.log (tail 20) ---");
            sb.AppendLine(ReadLogTailSafe(System.IO.Path.Combine(LogsDir, "service.log"), 20));
            sb.AppendLine("");
            sb.AppendLine("--- geodata-last-result.txt ---");
            sb.AppendLine(ReadLogTailSafe(System.IO.Path.Combine(LogsDir, "geodata-last-result.txt"), 20));

            return RedactSensitiveText(sb.ToString());
        }

        private void StartServiceBtn_Click(object sender, RoutedEventArgs e)
        {
            _startSvcBtn.IsEnabled = false;
            _diagText.Text = "Запускаем службу (подтвердите UAC)...";
            _diagText.Foreground = BrushFromHex("#C2A679");
            Task.Factory.StartNew(delegate()
            {
                int exitCode = -1;
                try
                {
                    ProcessStartInfo psi = new ProcessStartInfo();
                    psi.FileName = "powershell.exe";
                    psi.Arguments = "-NoProfile -NonInteractive -WindowStyle Hidden -ExecutionPolicy Bypass -File \"" + InstallAdminPath + "\"";
                    psi.Verb = "runas";
                    psi.UseShellExecute = true;
                    psi.WindowStyle = ProcessWindowStyle.Hidden;
                    using (Process p = Process.Start(psi))
                    {
                        if (p != null)
                        {
                            p.WaitForExit();
                            exitCode = p.ExitCode;
                        }
                    }
                }
                catch { }
                return exitCode;
            }).ContinueWith(delegate(Task<int> t)
            {
                this.Dispatcher.BeginInvoke(new Action(delegate()
                {
                    _startSvcBtn.IsEnabled = true;
                    if (_allowClose) return;
                    int ec = (t.Exception == null) ? t.Result : -1;
                    if (ec == 0)
                    {
                        _diagText.Text = "Служба запущена";
                        _diagText.Foreground = BrushFromHex("#A8C4B2");
                    }
                    else if (ec > 0)
                    {
                        _diagText.Text = "Служба ещё запускается или заблокирована (код " + ec + ") \u2014 см. logs\\install.log";
                        _diagText.Foreground = BrushFromHex("#C2A679");
                    }
                    else
                    {
                        _diagText.Text = "Запуск службы отменён";
                        _diagText.Foreground = BrushFromHex("#8E9299");
                    }
                    PollStatusAsync();
                }));
            });
        }

        private void SwAutostart_Changed(object sender, RoutedEventArgs e)
        {
            if (_updatingUi) return;
            bool enable = (_swAutostart.IsChecked == true);
            _autostartInFlight = true;
            Interlocked.Increment(ref _statusEpoch);
            _swAutostart.IsEnabled = false;
            _cachedRegAutostart = enable;
            SetRegistryAutostart(enable);
            string apiPath = enable ? "/config/autostart_vpn/on" : "/config/autostart_vpn/off";
            Task.Factory.StartNew(delegate()
            {
                DaemonStatus st = CallDaemonApi("POST", apiPath, null, 15000);
                if (!st.Online)
                {
                    Thread.Sleep(400);
                    st = CallDaemonApi("POST", apiPath, null, 15000);
                }
                if (!st.Online)
                {
                    TryPatchStateAutostartFallback(enable);
                }
                return st;
            }).ContinueWith(delegate(Task<DaemonStatus> t)
            {
                this.Dispatcher.BeginInvoke(new Action(delegate()
                {
                    _autostartInFlight = false;
                    _swAutostart.IsEnabled = true;
                    if (_allowClose) return;
                    DaemonStatus st = (t.Exception == null) ? t.Result : new DaemonStatus();
                    if (st.Online)
                    {
                        _diagText.Text = enable
                            ? "Автозапуск включён (окно в трей + автоподключение VPN)"
                            : "Автозапуск отключён (Windows и автоподключение VPN)";
                        _diagText.Foreground = BrushFromHex("#A8C4B2");
                        if (!_actionInFlight) ApplyStatus(st);
                    }
                    else
                    {
                        _diagText.Text = enable
                            ? "Автозапуск включён локально (служба не ответила)"
                            : "Автозапуск отключён локально (служба не ответила)";
                        _diagText.Foreground = BrushFromHex("#C2A679");
                    }
                }));
            });
        }

        private void SwFullVpn_Changed(object sender, RoutedEventArgs e)
        {
            if (_updatingUi) return;
            bool enable = (_swFullVpn.IsChecked == true);
            if (_actionInFlight || _fullVpnInFlight || _bypassRuInFlight)
            {
                _updatingUi = true;
                _swFullVpn.IsChecked = !enable;
                _updatingUi = false;
                return;
            }
            _fullVpnInFlight = true;
            Interlocked.Increment(ref _statusEpoch);
            _swFullVpn.IsEnabled = false;
            if (_swBypassRu != null) _swBypassRu.IsEnabled = false;
            string apiPath = enable ? "/config/full_vpn/on" : "/config/full_vpn/off";
            Task.Factory.StartNew(delegate()
            {
                return CallDaemonApi("POST", apiPath, null, 25000);
            }).ContinueWith(delegate(Task<DaemonStatus> t)
            {
                this.Dispatcher.BeginInvoke(new Action(delegate()
                {
                    _fullVpnInFlight = false;
                    if (_allowClose) return;
                    DaemonStatus st = (t.Exception == null) ? t.Result : new DaemonStatus();
                    if (st.Online)
                    {
                        _diagText.Text = enable
                            ? "Полный VPN включён: все программы и игры идут через туннель"
                            : "Сплит-режим возвращён: игры напрямую, браузеры и выбранные через VPN";
                        _diagText.Foreground = BrushFromHex("#A8C4B2");
                        if (!_actionInFlight) ApplyStatus(st);
                    }
                    else
                    {
                        _updatingUi = true;
                        _swFullVpn.IsChecked = !enable;
                        _updatingUi = false;
                        if (!_actionInFlight)
                        {
                            bool canCtrl = (_lastStatus != null && _lastStatus.Online && !_lastStatus.Starting);
                            _swFullVpn.IsEnabled = canCtrl;
                            if (_swBypassRu != null) _swBypassRu.IsEnabled = canCtrl;
                        }
                        _diagText.Text = "Не удалось переключить Полный VPN: служба не ответила";
                        _diagText.Foreground = BrushFromHex("#C2A679");
                    }
                }));
            });
        }

        private void SwBypassRu_Changed(object sender, RoutedEventArgs e)
        {
            if (_updatingUi) return;
            bool enable = (_swBypassRu.IsChecked == true);
            if (_actionInFlight || _fullVpnInFlight || _bypassRuInFlight)
            {
                _updatingUi = true;
                _swBypassRu.IsChecked = !enable;
                _updatingUi = false;
                return;
            }
            _bypassRuInFlight = true;
            Interlocked.Increment(ref _statusEpoch);
            _swBypassRu.IsEnabled = false;
            if (_swFullVpn != null) _swFullVpn.IsEnabled = false;
            string apiPath = enable ? "/config/bypass_ru/on" : "/config/bypass_ru/off";
            Task.Factory.StartNew(delegate()
            {
                return CallDaemonApi("POST", apiPath, null, 20000);
            }).ContinueWith(delegate(Task<DaemonStatus> t)
            {
                this.Dispatcher.BeginInvoke(new Action(delegate()
                {
                    _bypassRuInFlight = false;
                    if (_allowClose) return;
                    DaemonStatus st = (t.Exception == null) ? t.Result : new DaemonStatus();
                    if (st.Online)
                    {
                        _diagText.Text = enable
                            ? "Сайты РФ теперь идут напрямую (без VPN)"
                            : "Все сайты в браузерах идут через VPN";
                        _diagText.Foreground = BrushFromHex("#A8C4B2");
                        if (!_actionInFlight) ApplyStatus(st);
                    }
                    else
                    {
                        _updatingUi = true;
                        _swBypassRu.IsChecked = !enable;
                        _updatingUi = false;
                        if (!_actionInFlight)
                        {
                            bool canCtrl = (_lastStatus != null && _lastStatus.Online && !_lastStatus.Starting);
                            _swBypassRu.IsEnabled = canCtrl;
                            if (_swFullVpn != null) _swFullVpn.IsEnabled = canCtrl;
                        }
                        _diagText.Text = "Не удалось применить настройку: служба не ответила";
                        _diagText.Foreground = BrushFromHex("#C2A679");
                    }
                }));
            });
        }

        private void SwMinToTray_Changed(object sender, RoutedEventArgs e)
        {
            if (_updatingUi) return;
            _minimizeToTray = (_swMinToTray.IsChecked == true);
            SaveUiSettings();
        }

        private void SwHotkey_Changed(object sender, RoutedEventArgs e)
        {
            if (_updatingUi) return;
            _hotkeyEnabled = (_swHotkey.IsChecked == true);
            SaveUiSettings();
            SyncGlobalHotkey();
            if (_hotkeyEnabled && !_hotkeyRegistered)
            {
                _diagText.Text = "Ctrl+Alt+V занято другой программой";
                _diagText.Foreground = BrushFromHex("#C2A679");
            }
            else if (_hotkeyEnabled)
            {
                _diagText.Text = "Горячая клавиша Ctrl+Alt+V включена";
                _diagText.Foreground = BrushFromHex("#A8C4B2");
            }
            else
            {
                _diagText.Text = "Горячая клавиша Ctrl+Alt+V отключена";
                _diagText.Foreground = BrushFromHex("#8E9299");
            }
        }

        private static bool IsRegistryAutostartEnabled()
        {
            try
            {
                bool hasRun = false;
                using (RegistryKey key = Registry.CurrentUser.OpenSubKey(RunRegSubkey, false))
                {
                    if (key != null)
                    {
                        object val = key.GetValue(RunRegName);
                        hasRun = (val != null && !string.IsNullOrEmpty(val.ToString()));
                    }
                }
                if (!hasRun) return false;

                using (RegistryKey saKey = Registry.CurrentUser.OpenSubKey(StartupApprovedRunSubkey, false))
                {
                    if (saKey != null)
                    {
                        byte[] bytes = saKey.GetValue(RunRegName) as byte[];
                        if (bytes != null && bytes.Length > 0 && (((int)bytes[0] % 2) == 1))
                        {
                            return false;
                        }
                    }
                }
                return true;
            }
            catch { return false; }
        }

        private static void SetRegistryAutostart(bool enabled)
        {
            try
            {
                using (RegistryKey key = Registry.CurrentUser.OpenSubKey(RunRegSubkey, true))
                {
                    if (key != null)
                    {
                        if (enabled) key.SetValue(RunRegName, "\"" + ExePath + "\" --minimized", RegistryValueKind.String);
                        else key.DeleteValue(RunRegName, false);
                    }
                }
                if (enabled)
                {
                    using (RegistryKey saKey = Registry.CurrentUser.OpenSubKey(StartupApprovedRunSubkey, true))
                    {
                        if (saKey != null)
                        {
                            saKey.DeleteValue(RunRegName, false);
                        }
                    }
                }
            }
            catch { }
        }

        private static bool TryPatchStateAutostartFallback(bool enable)
        {
            try
            {
                if (!File.Exists(StateJsonPath)) return false;
                UTF8Encoding utf8 = new UTF8Encoding(false);
                string raw = File.ReadAllText(StateJsonPath, utf8);
                string val = enable ? "true" : "false";
                string updated = Regex.Replace(raw, "\"autostart_vpn\"\\s*:\\s*(true|false)", "\"autostart_vpn\":" + val);
                if (updated != raw)
                {
                    File.WriteAllText(StateJsonPath, updated, utf8);
                    return true;
                }
                return Regex.IsMatch(raw, "\"autostart_vpn\"\\s*:\\s*" + val);
            }
            catch { return false; }
        }

        private void LoadUiSettings()
        {
            try
            {
                if (File.Exists(UiSettingsPath))
                {
                    string json = File.ReadAllText(UiSettingsPath, Encoding.UTF8);
                    JavaScriptSerializer ser = new JavaScriptSerializer();
                    Dictionary<string, object> d = ser.Deserialize<Dictionary<string, object>>(json);
                    if (d != null)
                    {
                        if (d.ContainsKey("minimize_to_tray")) _minimizeToTray = GetBool(d, "minimize_to_tray");
                        if (d.ContainsKey("hotkey_enabled")) _hotkeyEnabled = GetBool(d, "hotkey_enabled");
                    }
                }
            }
            catch
            {
                _minimizeToTray = true;
                _hotkeyEnabled = true;
            }
        }

        private void SaveUiSettings()
        {
            try
            {
                string json = string.Format(
                    "{{\r\n  \"minimize_to_tray\": {0},\r\n  \"hotkey_enabled\": {1}\r\n}}\r\n",
                    _minimizeToTray ? "true" : "false",
                    _hotkeyEnabled ? "true" : "false"
                );
                File.WriteAllText(UiSettingsPath, json, new UTF8Encoding(false));
            }
            catch { }
        }

        private static bool IsLocalPortOpen(int port, int timeoutMs)
        {
            if (port <= 0) return false;
            try
            {
                using (TcpClient tcp = new TcpClient())
                {
                    IAsyncResult iar = tcp.BeginConnect("127.0.0.1", port, null, null);
                    try
                    {
                        if (iar.AsyncWaitHandle.WaitOne(timeoutMs))
                        {
                            tcp.EndConnect(iar);
                            return true;
                        }
                    }
                    finally
                    {
                        try { if (iar != null && iar.AsyncWaitHandle != null) iar.AsyncWaitHandle.Close(); } catch { }
                    }
                }
            }
            catch { }
            return false;
        }

        private static void RunLaunchProxy(int socksPort, int httpPort, string targetExe, string extraArgs)
        {
            try
            {
                if (string.IsNullOrEmpty(targetExe) || !File.Exists(targetExe)) return;
                bool proxyListening = IsLocalPortOpen(httpPort, 80) || IsLocalPortOpen(socksPort, 80);
                if (!proxyListening && File.Exists(StateJsonPath))
                {
                    string statusRaw = CallDaemonRawJson("GET", "/status", null, 250);
                    if (!string.IsNullOrEmpty(statusRaw))
                    {
                        DaemonStatus quickSt = ParseStatusJsonPublic(statusRaw);
                        if (quickSt != null && quickSt.Online && (quickSt.VpnEnabled || quickSt.Starting))
                        {
                            for (int retry = 0; retry < 8 && !proxyListening; retry++)
                            {
                                Thread.Sleep(150);
                                proxyListening = IsLocalPortOpen(httpPort, 80) || IsLocalPortOpen(socksPort, 80);
                            }
                        }
                    }
                }
                ProcessStartInfo psi = new ProcessStartInfo();
                psi.FileName = targetExe;
                if (!string.IsNullOrEmpty(extraArgs))
                {
                    psi.Arguments = extraArgs;
                }
                string wd = System.IO.Path.GetDirectoryName(targetExe);
                if (!string.IsNullOrEmpty(wd) && Directory.Exists(wd))
                {
                    psi.WorkingDirectory = wd;
                }
                psi.UseShellExecute = false;

                if (proxyListening && !IsJetBrainsIdeExe(targetExe))
                {
                    if (socksPort > 0)
                    {
                        string sp = "socks5h://127.0.0.1:" + socksPort;
                        psi.EnvironmentVariables["ALL_PROXY"] = sp;
                        psi.EnvironmentVariables["all_proxy"] = sp;
                    }
                    if (httpPort > 0)
                    {
                        string hp = "http://127.0.0.1:" + httpPort;
                        psi.EnvironmentVariables["HTTP_PROXY"] = hp;
                        psi.EnvironmentVariables["http_proxy"] = hp;
                        psi.EnvironmentVariables["HTTPS_PROXY"] = hp;
                        psi.EnvironmentVariables["https_proxy"] = hp;
                    }
                    string noProxyVal = BuildNoProxyEnvValue();
                    psi.EnvironmentVariables["NO_PROXY"] = noProxyVal;
                    psi.EnvironmentVariables["no_proxy"] = noProxyVal;
                }

                try
                {
                    using (Process p = Process.Start(psi)) { }
                }
                catch
                {
                    ProcessStartInfo fallback = new ProcessStartInfo();
                    fallback.FileName = targetExe;
                    if (!string.IsNullOrEmpty(extraArgs)) fallback.Arguments = extraArgs;
                    if (!string.IsNullOrEmpty(wd) && Directory.Exists(wd)) fallback.WorkingDirectory = wd;
                    fallback.UseShellExecute = true;
                    using (Process p = Process.Start(fallback)) { }
                }
            }
            catch { }
        }

        private static string QuoteWin32Arg(string arg)
        {
            if (arg == null) return "\"\"";
            if (arg.Length > 0 && arg.IndexOfAny(new char[] { ' ', '\t', '\n', '\v', '"' }) < 0)
            {
                return arg;
            }
            StringBuilder sb = new StringBuilder();
            sb.Append('"');
            for (int i = 0; i < arg.Length; i++)
            {
                int bs = 0;
                while (i < arg.Length && arg[i] == '\\')
                {
                    bs++;
                    i++;
                }
                if (i == arg.Length)
                {
                    sb.Append('\\', bs * 2);
                    break;
                }
                if (arg[i] == '"')
                {
                    sb.Append('\\', bs * 2 + 1).Append('"');
                }
                else
                {
                    sb.Append('\\', bs).Append(arg[i]);
                }
            }
            sb.Append('"');
            return sb.ToString();
        }

        [STAThread]
        public static void Main(string[] args)
        {
            if (args != null && args.Length >= 1 && string.Equals(args[0], "--uninstall", StringComparison.OrdinalIgnoreCase))
            {
                System.Windows.MessageBoxResult confirm = System.Windows.MessageBox.Show(
                    "Полностью удалить UnityMesh VPN, службу SYSTEM, Wintun, правила NRPT, прокси браузеров, Spotify и данные обновлятора?",
                    "Полное удаление UnityMesh VPN",
                    System.Windows.MessageBoxButton.YesNo,
                    System.Windows.MessageBoxImage.Warning,
                    System.Windows.MessageBoxResult.No);
                if (confirm == System.Windows.MessageBoxResult.Yes)
                {
                    string errMsg;
                    if (!LaunchFullUninstallElevated(out errMsg))
                    {
                        System.Windows.MessageBox.Show(
                            "Не удалось запустить удаление: " + errMsg,
                            "UnityMesh VPN",
                            System.Windows.MessageBoxButton.OK,
                            System.Windows.MessageBoxImage.Error);
                    }
                }
                return;
            }

            if (args != null && args.Length >= 1 && string.Equals(args[0], "--launch-proxy", StringComparison.OrdinalIgnoreCase))
            {
                if (args.Length < 4) return;
                int sp = 0;
                int hp = 0;
                int.TryParse(args[1], out sp);
                int.TryParse(args[2], out hp);
                string targetExe = args[3];
                StringBuilder extra = new StringBuilder();
                for (int i = 4; i < args.Length; i++)
                {
                    if (extra.Length > 0) extra.Append(' ');
                    extra.Append(QuoteWin32Arg(args[i]));
                }
                RunLaunchProxy(sp, hp, targetExe, extra.ToString());
                return;
            }

            ServicePointManager.SecurityProtocol = (SecurityProtocolType)3072 | SecurityProtocolType.Tls12;
            ServicePointManager.Expect100Continue = false;
            ServicePointManager.DefaultConnectionLimit = 16;

            bool createdNew = false;
            Mutex mutex = null;
            EventWaitHandle showEvent = null;
            try
            {
                mutex = new Mutex(true, @"Local\UnityMeshVPN_GUI_SingleInstance", out createdNew);
            }
            catch (UnauthorizedAccessException)
            {
                createdNew = false;
            }

            try
            {
                showEvent = new EventWaitHandle(false, EventResetMode.AutoReset, ShowEventName);
            }
            catch (UnauthorizedAccessException)
            {
                try { showEvent = EventWaitHandle.OpenExisting(ShowEventName); } catch { }
            }

            if (!createdNew)
            {
                if (showEvent != null)
                {
                    try { showEvent.Set(); } catch { }
                    try { showEvent.Close(); } catch { }
                }
                if (mutex != null) { try { mutex.Close(); } catch { } }
                return;
            }

            bool startMinimized = false;
            if (args != null)
            {
                foreach (string a in args)
                {
                    if (string.Equals(a, "--minimized", StringComparison.OrdinalIgnoreCase))
                    {
                        startMinimized = true;
                    }
                }
            }

            WpfApplication app = new WpfApplication();
            app.ShutdownMode = ShutdownMode.OnExplicitShutdown;
            try
            {
                Style st = MainWindow.CreateMatteScrollBarStyle();
                if (st != null) app.Resources.Add(typeof(ScrollBar), st);
            }
            catch { }
            MainWindow win = new MainWindow(startMinimized, showEvent);
            app.SessionEnding += delegate { win.PrepareForSessionEnd(); };
            app.MainWindow = win;
            if (!startMinimized)
            {
                win.Show();
            }
            app.Run();

            try { win.PrepareForSessionEnd(); } catch { }
            if (showEvent != null)
            {
                try { showEvent.Set(); } catch { }
                try { showEvent.Close(); } catch { }
            }
            if (mutex != null) { try { mutex.ReleaseMutex(); mutex.Close(); } catch { } }
        }
    }
}
