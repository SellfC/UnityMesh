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
        private void StartPolling(bool startMinimized)
        {
            _pollTimer = new DispatcherTimer();
            _pollTimer.Interval = TimeSpan.FromMilliseconds(startMinimized ? PollHiddenMs : PollVisibleMs);
            _pollTimer.Tick += delegate { PollStatusAsync(); };
            _pollTimer.Start();
            PollStatusAsync();
        }

        private void PollStatusAsync()
        {
            if (_actionInFlight || _pollInFlight || _allowClose || _exiting) return;
            _pollInFlight = true;
            int capturedEpoch = Thread.VolatileRead(ref _statusEpoch);
            bool pollTrafficNow = IsWindowActivelyShown();
            Task.Factory.StartNew(delegate()
            {
                DaemonStatus st = FetchDaemonStatus();
                if (pollTrafficNow && st.Online && st.VpnEnabled)
                {
                    long dn, up;
                    if (FetchXrayTrafficBytes(out dn, out up))
                    {
                        st.TrafficDownBytes = dn;
                        st.TrafficUpBytes = up;
                    }
                }
                return st;
            }).ContinueWith(delegate(Task<DaemonStatus> t)
            {
                _pollInFlight = false;
                if (_actionInFlight || Thread.VolatileRead(ref _statusEpoch) != capturedEpoch) return;
                DaemonStatus st = (t.Exception == null) ? t.Result : new DaemonStatus();
                this.Dispatcher.BeginInvoke(new Action(delegate()
                {
                    if (!_allowClose && !_actionInFlight && Thread.VolatileRead(ref _statusEpoch) == capturedEpoch)
                    {
                        ApplyStatus(st);
                    }
                }));
            });
        }

        private static bool FetchXrayTrafficBytes(out long downBytes, out long upBytes)
        {
            downBytes = -1;
            upBytes = -1;
            try
            {
                HttpWebRequest req = (HttpWebRequest)WebRequest.Create("http://127.0.0.1:10814/debug/vars");
                req.Method = "GET";
                req.Proxy = null;
                req.Timeout = 400;
                req.ReadWriteTimeout = 400;
                using (HttpWebResponse resp = (HttpWebResponse)req.GetResponse())
                using (Stream stream = resp.GetResponseStream())
                using (StreamReader reader = new StreamReader(stream, Encoding.UTF8))
                {
                    string json = reader.ReadToEnd();
                    if (string.IsNullOrEmpty(json)) return false;
                    JavaScriptSerializer ser = new JavaScriptSerializer();
                    Dictionary<string, object> root = ser.Deserialize<Dictionary<string, object>>(json);
                    object statsObj;
                    if (root == null || !root.TryGetValue("stats", out statsObj)) return false;
                    Dictionary<string, object> stats = statsObj as Dictionary<string, object>;
                    object outObj;
                    if (stats == null || !stats.TryGetValue("outbound", out outObj)) return false;
                    Dictionary<string, object> outbound = outObj as Dictionary<string, object>;
                    object proxyObj;
                    if (outbound == null || !outbound.TryGetValue("proxy", out proxyObj)) return false;
                    Dictionary<string, object> proxyStats = proxyObj as Dictionary<string, object>;
                    if (proxyStats == null) return false;
                    object dnVal, upVal;
                    long dn = 0, up = 0;
                    if (proxyStats.TryGetValue("downlink", out dnVal) && dnVal != null) long.TryParse(dnVal.ToString(), out dn);
                    if (proxyStats.TryGetValue("uplink", out upVal) && upVal != null) long.TryParse(upVal.ToString(), out up);
                    downBytes = dn;
                    upBytes = up;
                    return true;
                }
            }
            catch (WebException wex)
            {
                try { if (wex.Response != null) wex.Response.Close(); } catch { }
                return false;
            }
            catch { return false; }
        }

        private static string FormatSpeed(double bytesPerSec)
        {
            if (bytesPerSec < 0) bytesPerSec = 0;
            double kbps = (bytesPerSec * 8.0) / 1000.0;
            if (kbps >= 1000.0)
            {
                return string.Format("{0:F1} Мбит/с", kbps / 1000.0);
            }
            return string.Format("{0:F0} Кбит/с", kbps);
        }

        private static string FormatBytes(long totalBytes)
        {
            if (totalBytes <= 0) return "0 МБ";
            if (totalBytes < 1048576L)
            {
                return string.Format("{0:F0} КБ", Math.Max(1.0, totalBytes / 1024.0));
            }
            if (totalBytes < 1073741824L)
            {
                return string.Format("{0:F1} МБ", totalBytes / 1048576.0);
            }
            return string.Format("{0:F2} ГБ", totalBytes / 1073741824.0);
        }

        private static string ReadToken(bool forceReload)
        {
            if (!forceReload && !string.IsNullOrEmpty(_cachedToken)) return _cachedToken;
            try
            {
                if (File.Exists(TokenPath))
                {
                    _cachedToken = File.ReadAllText(TokenPath, Encoding.UTF8).Trim();
                    return _cachedToken;
                }
            }
            catch { }
            return _cachedToken;
        }

        public static string EscapeJson(string s)
        {
            if (s == null) return "";
            StringBuilder sb = new StringBuilder();
            foreach (char ch in s)
            {
                if (ch == '"') sb.Append("\\\"");
                else if (ch == '\\') sb.Append("\\\\");
                else if (ch == '\r') sb.Append("\\r");
                else if (ch == '\n') sb.Append("\\n");
                else if (ch == '\t') sb.Append("\\t");
                else if (ch < ' ') sb.AppendFormat("\\u{0:x4}", (int)ch);
                else sb.Append(ch);
            }
            return sb.ToString();
        }

        private static string BuildJsonObject(string[,] pairs)
        {
            StringBuilder sb = new StringBuilder();
            sb.Append('{');
            for (int i = 0; i < pairs.GetLength(0); i++)
            {
                if (i > 0) sb.Append(',');
                sb.Append('"').Append(EscapeJson(pairs[i, 0])).Append("\":\"")
                  .Append(EscapeJson(pairs[i, 1])).Append('"');
            }
            sb.Append('}');
            return sb.ToString();
        }

        private static string CallDaemonRawJson(string method, string path, string jsonBody, int timeoutMs)
        {
            for (int attempt = 0; attempt < 2; attempt++)
            {
                try
                {
                    string token = ReadToken(attempt > 0);
                    if (string.IsNullOrEmpty(token)) return null;

                    HttpWebRequest req = (HttpWebRequest)WebRequest.Create(ApiBase + path);
                    req.Method = method;
                    req.Proxy = null;
                    req.Timeout = timeoutMs;
                    req.ReadWriteTimeout = timeoutMs;
                    req.Headers.Add("X-UnityMesh-Token", token);

                    if (method == "POST")
                    {
                        if (string.IsNullOrEmpty(jsonBody))
                        {
                            req.ContentLength = 0;
                        }
                        else
                        {
                            byte[] data = Encoding.UTF8.GetBytes(jsonBody);
                            req.ContentType = "application/json; charset=utf-8";
                            req.ContentLength = data.Length;
                            using (Stream reqStream = req.GetRequestStream())
                            {
                                reqStream.Write(data, 0, data.Length);
                            }
                        }
                    }

                    using (HttpWebResponse resp = (HttpWebResponse)req.GetResponse())
                    using (Stream stream = resp.GetResponseStream())
                    using (StreamReader reader = new StreamReader(stream, Encoding.UTF8))
                    {
                        return reader.ReadToEnd();
                    }
                }
                catch (WebException wex)
                {
                    HttpWebResponse errResp = wex.Response as HttpWebResponse;
                    try
                    {
                        if (attempt == 0 && errResp != null &&
                            (errResp.StatusCode == HttpStatusCode.Unauthorized || errResp.StatusCode == HttpStatusCode.Forbidden))
                        {
                            _cachedToken = "";
                            continue;
                        }
                        return null;
                    }
                    finally
                    {
                        if (errResp != null) { try { errResp.Close(); } catch { } }
                    }
                }
                catch
                {
                    return null;
                }
            }
            return null;
        }

        private static AppAutoFixResult CallAppAutoFix(string appId)
        {
            AppAutoFixResult res = new AppAutoFixResult();
            try
            {
                string body = "{\"id\":\"" + EscapeJson(appId) + "\"}";
                string json = CallDaemonRawJson("POST", "/apps/autofix", body, 60000);
                if (string.IsNullOrEmpty(json)) return res;

                JavaScriptSerializer ser = new JavaScriptSerializer();
                Dictionary<string, object> d = ser.Deserialize<Dictionary<string, object>>(json);
                if (d == null) return res;

                res.Ok = GetBool(d, "ok");
                res.Relaunch = GetBool(d, "relaunch");
                res.FullVpn = GetBool(d, "full_vpn");
                res.Exe = GetStr(d, "exe");
                res.Mode = GetStr(d, "mode");
                res.Port = GetInt(d, "port");
                res.HttpPort = GetInt(d, "http_port");
                res.Killed = GetInt(d, "killed");
                res.Message = GetStr(d, "message");
            }
            catch
            {
                res.Ok = false;
            }
            return res;
        }

        private static AppDiagResult CallAppDiagnose(string appId)
        {
            AppDiagResult res = new AppDiagResult();
            try
            {
                string body = "{\"id\":\"" + EscapeJson(appId) + "\"}";
                string json = CallDaemonRawJson("POST", "/apps/diagnose", body, 20000);
                if (string.IsNullOrEmpty(json)) return res;

                JavaScriptSerializer ser = new JavaScriptSerializer();
                Dictionary<string, object> d = ser.Deserialize<Dictionary<string, object>>(json);
                if (d == null) return res;

                res.Ok = GetBool(d, "ok");
                res.Status = GetStr(d, "status");
                res.AppName = GetStr(d, "app_name");
                res.Mode = GetStr(d, "mode");
                res.Port = GetInt(d, "port");
                res.Pids = GetInt(d, "pids");
                res.ViaProxy = GetInt(d, "via_proxy");
                res.ViaTun = GetInt(d, "via_tun");
                res.Direct = GetInt(d, "direct");
                res.Udp = GetInt(d, "udp");
                res.Summary = GetStr(d, "summary");
                res.Hint = GetStr(d, "hint");

                object sampObj;
                if (d.TryGetValue("sample_direct", out sampObj) && sampObj is IEnumerable)
                {
                    foreach (object sItem in (IEnumerable)sampObj)
                    {
                        if (sItem != null && !string.IsNullOrWhiteSpace(sItem.ToString()))
                        {
                            res.SampleDirect.Add(sItem.ToString().Trim());
                        }
                    }
                }
            }
            catch
            {
                res.Ok = false;
            }
            return res;
        }

        private static DaemonStatus CallDaemonApi(string method, string path, string jsonBody, int timeoutMs)
        {
            try
            {
                string json = CallDaemonRawJson(method, path, jsonBody, timeoutMs);
                return ParseStatusJsonPublic(json);
            }
            catch
            {
                return new DaemonStatus();
            }
        }

        public static DaemonStatus ParseStatusJsonPublic(string json)
        {
            DaemonStatus status = new DaemonStatus();
            try
            {
                if (string.IsNullOrEmpty(json)) return status;

                JavaScriptSerializer ser = new JavaScriptSerializer();
                Dictionary<string, object> d = ser.Deserialize<Dictionary<string, object>>(json);
                if (d != null)
                {
                    status.Online = true;
                    status.Starting = GetBool(d, "starting");
                    status.VpnEnabled = GetBool(d, "vpn_enabled");
                    status.DiscordTunEnabled = GetBool(d, "discord_tun_enabled");
                    status.AutostartVpn = GetBool(d, "autostart_vpn");
                    status.BypassRu = d.ContainsKey("bypass_ru") ? GetBool(d, "bypass_ru") : true;
                    status.FullVpn = d.ContainsKey("full_vpn") ? GetBool(d, "full_vpn") : false;
                    status.XrayRunning = GetBool(d, "xray_running");
                    status.XrayMode = GetStr(d, "xray_mode");
                    status.SingboxRunning = GetBool(d, "singbox_running");
                    status.SocksListening = GetBool(d, "socks_listening");
                    status.TunUp = GetBool(d, "tun_up");
                    status.TunMetric = GetInt(d, "tun_metric");
                    status.DefaultRouteIface = GetStr(d, "default_route_iface");
                    status.NrptActive = GetBool(d, "nrpt_active");
                    status.UptimeSec = GetInt(d, "uptime_sec");
                    status.ActiveProfile = GetStr(d, "active_profile");
                    status.ActiveProfileLabel = GetStr(d, "active_profile_label");
                    status.ActivePort = GetInt(d, "active_port");
                    string prefProf = GetStr(d, "preferred_profile");
                    status.PreferredProfile = !string.IsNullOrEmpty(prefProf) ? prefProf : "auto";
                    status.LatencyMs = d.ContainsKey("latency_ms") ? GetInt(d, "latency_ms") : -1;
                    status.ServerHost = GetStr(d, "server_host");
                    status.SubscriptionsCount = d.ContainsKey("subscriptions_count") ? GetInt(d, "subscriptions_count") : 0;
                    status.TotalNodes = d.ContainsKey("total_nodes") ? GetInt(d, "total_nodes") : 0;
                    status.LastErrorCode = GetStr(d, "last_error_code");
                    status.LastErrorDetail = GetStr(d, "last_error_detail");

                    object custDirectObj;
                    if (d.TryGetValue("custom_direct_domains", out custDirectObj) && custDirectObj is IEnumerable)
                    {
                        foreach (object cdItem in (IEnumerable)custDirectObj)
                        {
                            if (cdItem != null && !string.IsNullOrWhiteSpace(cdItem.ToString()))
                            {
                                status.CustomDirectDomains.Add(cdItem.ToString().Trim());
                            }
                        }
                    }
                    object custProxyObj;
                    if (d.TryGetValue("custom_proxy_domains", out custProxyObj) && custProxyObj is IEnumerable)
                    {
                        foreach (object cpItem in (IEnumerable)custProxyObj)
                        {
                            if (cpItem != null && !string.IsNullOrWhiteSpace(cpItem.ToString()))
                            {
                                status.CustomProxyDomains.Add(cpItem.ToString().Trim());
                            }
                        }
                    }

                    object appsObj;
                    if (d.TryGetValue("apps", out appsObj) && appsObj is IEnumerable)
                    {
                        foreach (object item in (IEnumerable)appsObj)
                        {
                            Dictionary<string, object> ad = item as Dictionary<string, object>;
                            if (ad == null) continue;
                            AppEntry ae = new AppEntry();
                            ae.Id = GetStr(ad, "id");
                            ae.Name = GetStr(ad, "name");
                            ae.Exe = GetStr(ad, "exe");
                            ae.Mode = GetStr(ad, "mode");
                            ae.Port = GetInt(ad, "port");
                            ae.HttpPort = GetInt(ad, "http_port");
                            ae.Enabled = GetBool(ad, "enabled");
                            ae.Builtin = GetBool(ad, "builtin");
                            ae.Domains = GetStr(ad, "domains");
                            status.Apps.Add(ae);
                        }
                    }
                }
                return status;
            }
            catch
            {
                status.Online = false;
                return status;
            }
        }

        private static DaemonStatus FetchDaemonStatus()
        {
            return CallDaemonApi("GET", "/status", null, 6000);
        }

        public static bool GetBool(Dictionary<string, object> d, string key)
        {
            object val;
            if (d.TryGetValue(key, out val) && val is bool) return (bool)val;
            return false;
        }

        public static int GetInt(Dictionary<string, object> d, string key)
        {
            object val;
            if (d.TryGetValue(key, out val) && val != null)
            {
                int n;
                if (int.TryParse(val.ToString(), out n)) return n;
            }
            return 0;
        }

        public static string GetStr(Dictionary<string, object> d, string key)
        {
            object val;
            if (d.TryGetValue(key, out val) && val != null) return val.ToString();
            return "";
        }

        private static bool IsVpnInterface(string iface)
        {
            if (string.IsNullOrEmpty(iface)) return false;
            string low = iface.ToLowerInvariant();
            return low.Contains("unitymesh") || low.Contains("happ") || low.Contains("wintun") ||
                   low.Contains("wireguard") || low.Contains("utun") || low.Contains("tun") || low.Contains("tap");
        }

        private static string FormatDaemonErrorMessage(string code, string detail)
        {
            string prefix;
            switch (code)
            {
                case "no_subscription_nodes":
                    prefix = "Нет серверов подписки";
                    break;
                case "hy2_start_failed":
                    prefix = "Ошибка запуска Hysteria2";
                    break;
                case "xray_config_failed":
                case "xray_launch_failed":
                case "xray_exited_early":
                case "xray_start_failed":
                    prefix = "Ошибка ядра Xray";
                    break;
                case "singbox_config_failed":
                case "singbox_launch_failed":
                case "singbox_tun_failed":
                    prefix = "Ошибка TUN (Sing-Box)";
                    break;
                default:
                    prefix = "Ошибка (" + code + ")";
                    break;
            }
            if (!string.IsNullOrEmpty(detail))
            {
                return prefix + ": " + detail;
            }
            return prefix;
        }

        private void ApplyStatus(DaemonStatus st)
        {
            if (!st.Online)
            {
                _consecutiveOfflinePolls++;
                bool portBusy = IsLocalPortOpen(10810, 120);
                int offlineLimit = portBusy ? 8 : 3;
                if (_lastStatus != null && _lastStatus.Online && _consecutiveOfflinePolls < offlineLimit)
                {
                    if (_lastHeroVisualState == "transition")
                    {
                        int savedConsec = _consecutiveOfflinePolls;
                        ApplyStatus(_lastStatus);
                        _consecutiveOfflinePolls = savedConsec;
                    }
                    return;
                }
                _lastStatus = st;
                if (_lastHeroVisualState != "offline")
                {
                    _lastHeroVisualState = "offline";
                    _daemonBanner.Visibility = Visibility.Visible;
                    _powerButton.IsEnabled = false;
                    if (_swFullVpn != null) _swFullVpn.IsEnabled = false;
                    if (_swBypassRu != null) _swBypassRu.IsEnabled = false;
                    if (_homeChannelBtn != null) _homeChannelBtn.IsEnabled = false;
                    if (_homeChannelBtnText != null) _homeChannelBtnText.Text = "\u2014";
                    if (_domainsBtn != null) _domainsBtn.IsEnabled = false;
                    if (_domainsBtnText != null) _domainsBtnText.Text = "Настроить";
                    if (_subsBtn != null) _subsBtn.IsEnabled = false;
                    if (_subsBtnText != null) _subsBtnText.Text = "Настроить";
                    if (_leakCheckBtn != null) _leakCheckBtn.IsEnabled = false;
                    if (_geodataBtn != null) _geodataBtn.IsEnabled = false;
                    _reconnectBtn.IsEnabled = false;
                    if (_repairBtn != null) _repairBtn.IsEnabled = false;
                    _rescanBrowsersBtn.IsEnabled = false;
                    _addAppBtn.IsEnabled = false;

                    SetHeroDotPulse(false);
                    SetHeroVisualTheme("offline", "Служба не запущена", "#C2A679", "#C2A679",
                        "#C2A679", "#262018", "#544632");

                    _statusTitle.Text = "Служба не запущена";
                    _statusTitle.Foreground = BrushFromHex("#D8C3A0");
                    _lastHeroSub = "";
                    _statusSub.Text = "Нажмите \u00abЗапустить (UAC)\u00bb выше";
                    _statusSub.ToolTip = null;
                    _uptimeText.Text = "Нет связи";
                    _uptimeText.Foreground = BrushFromHex("#C2A679");
                    _pingText.Text = "\u2014";
                    _pingText.Foreground = BrushFromHex("#6E7278");
                    if (_pingPill != null) _pingPill.BorderBrush = BrushFromHex("#282B30");
                }
                ResetTrafficDisplay();

                SetBadge(_gamesBadge, _gamesBadgeText, "Нет службы", "#202327", "#8E9299");
                RebuildAppsList(st);

                if (_trayIcon != null && _lastTrayMode != "offline")
                {
                    _lastTrayMode = "offline";
                    _trayIcon.Icon = _icoWarn;
                    _trayIcon.Text = "UnityMesh VPN \u2014 Служба не запущена";
                    _trayToggleItem.Text = "Служба не запущена";
                    _trayToggleItem.Enabled = false;
                    _trayReconnectItem.Enabled = false;
                    if (_trayChannelMenu != null) _trayChannelMenu.Enabled = false;
                    if (_trayFullVpnItem != null) _trayFullVpnItem.Enabled = false;
                    if (_trayBypassRuItem != null) _trayBypassRuItem.Enabled = false;
                }
                return;
            }

            bool wasOffline = (_lastStatus == null || !_lastStatus.Online);
            _consecutiveOfflinePolls = 0;
            _lastStatus = st;
            if (!st.Starting && !st.VpnEnabled && !string.IsNullOrEmpty(st.LastErrorCode))
            {
                string errSig = st.LastErrorCode + "|" + (st.LastErrorDetail ?? "");
                if (errSig != _lastShownDaemonError && _diagText != null)
                {
                    _lastShownDaemonError = errSig;
                    _diagText.Text = FormatDaemonErrorMessage(st.LastErrorCode, st.LastErrorDetail);
                    _diagText.Foreground = BrushFromHex("#C88A82");
                }
            }
            else if (!string.IsNullOrEmpty(_lastShownDaemonError) && (st.VpnEnabled || string.IsNullOrEmpty(st.LastErrorCode)))
            {
                _lastShownDaemonError = "";
            }
            if (!string.IsNullOrEmpty(st.ServerHost) && st.ServerHost != _vpnServerHost)
            {
                _vpnServerHost = st.ServerHost;
            }
            if (wasOffline)
            {
                RefreshOriginGeoAsync(false);
            }
            RefreshDestGeoAsync(false, st.ActiveProfile, st.ActiveProfileLabel, st.ServerHost, st.VpnEnabled);
            if (_switchRequestedByAction && !_destGeoInFlight && st.VpnEnabled)
            {
                _switchRequestedByAction = false;
                if (_mapRetractHoldAtOrigin) StartLaunchFromOriginToDest(_destLat, _destLon, _destCity);
                else if (!_modalDialogOpen) StartDestSwitchTransition(_destLat, _destLon, _destCity);
            }
            else if (!st.VpnEnabled)
            {
                _switchRequestedByAction = false;
                _mapRetractHoldAtOrigin = false;
            }
            if (st.SubscriptionsCount > 0 && (_cachedSubs == null || _cachedSubs.Count != st.SubscriptionsCount))
            {
                RefreshCachedSubscriptionsAsync();
            }
            else if (st.SubscriptionsCount == 0 && _cachedSubs != null && _cachedSubs.Count > 0)
            {
                _cachedSubs.Clear();
            }

            if (_daemonBanner.Visibility != Visibility.Collapsed) _daemonBanner.Visibility = Visibility.Collapsed;
            bool controlsReady = !st.Starting;
            if (_powerButton.IsEnabled != controlsReady) _powerButton.IsEnabled = controlsReady;
            if (_swFullVpn != null && !_fullVpnInFlight && _swFullVpn.IsEnabled != controlsReady) _swFullVpn.IsEnabled = controlsReady;
            if (_swBypassRu != null && !_bypassRuInFlight && _swBypassRu.IsEnabled != controlsReady) _swBypassRu.IsEnabled = controlsReady;
            string shortProf = FormatPreferredProfileShort(st.PreferredProfile, st);
            if (_homeChannelBtn != null && _homeChannelBtn.IsEnabled != controlsReady) _homeChannelBtn.IsEnabled = controlsReady;
            if (_homeChannelBtnText != null && _homeChannelBtnText.Text != shortProf) _homeChannelBtnText.Text = shortProf;
            if (_domainsBtn.IsEnabled != controlsReady) _domainsBtn.IsEnabled = controlsReady;
            int domRulesCnt = ((st.CustomDirectDomains != null) ? st.CustomDirectDomains.Count : 0) +
                              ((st.CustomProxyDomains != null) ? st.CustomProxyDomains.Count : 0);
            _domainsBtnText.Text = (domRulesCnt > 0) ? ("Настроить (" + domRulesCnt + ")") : "Настроить";
            if (_subsBtn != null && _subsBtn.IsEnabled != controlsReady) _subsBtn.IsEnabled = controlsReady;
            if (_subsBtnText != null) _subsBtnText.Text = (st.SubscriptionsCount > 0) ? ("Открыть (" + st.SubscriptionsCount + ")") : "Настроить";
            if (_leakCheckBtn != null && _leakCheckBtn.IsEnabled != controlsReady) _leakCheckBtn.IsEnabled = controlsReady;
            if (_geodataBtn != null && _geodataBtn.IsEnabled != controlsReady) _geodataBtn.IsEnabled = controlsReady;
            if (_reconnectBtn.IsEnabled != controlsReady) _reconnectBtn.IsEnabled = controlsReady;
            if (_repairBtn != null && !_repairBtn.IsEnabled) _repairBtn.IsEnabled = true;
            if (_rescanBrowsersBtn.IsEnabled != controlsReady) _rescanBrowsersBtn.IsEnabled = controlsReady;
            if (_addAppBtn.IsEnabled != controlsReady) _addAppBtn.IsEnabled = controlsReady;

            _updatingUi = true;
            try
            {
                if (!_fullVpnInFlight)
                {
                    if (_swFullVpn.IsChecked != st.FullVpn) _swFullVpn.IsChecked = st.FullVpn;
                }
                if (!_bypassRuInFlight)
                {
                    if (_swBypassRu.IsChecked != st.BypassRu) _swBypassRu.IsChecked = st.BypassRu;
                }
                if (!_autostartInFlight)
                {
                    _cachedRegAutostart = IsRegistryAutostartEnabled();
                    bool desiredAuto = st.AutostartVpn && _cachedRegAutostart;
                    if (_swAutostart.IsChecked != desiredAuto) _swAutostart.IsChecked = desiredAuto;

                    if (!_cachedRegAutostart && st.AutostartVpn && !_autoSyncTriggered)
                    {
                        _autoSyncTriggered = true;
                        Interlocked.Increment(ref _statusEpoch);
                        Task.Factory.StartNew(delegate()
                        {
                            CallDaemonApi("POST", "/config/autostart_vpn/off", null, 5000);
                        });
                    }
                    else if (_cachedRegAutostart == st.AutostartVpn)
                    {
                        _autoSyncTriggered = false;
                    }
                }
            }
            finally
            {
                _updatingUi = false;
            }

            if (st.VpnEnabled)
            {
                string profLabel = !string.IsNullOrEmpty(st.ActiveProfileLabel) ? st.ActiveProfileLabel : "XHTTP :443 (TLS)";
                string pinTag = "";
                if (!string.IsNullOrEmpty(st.PreferredProfile) && st.PreferredProfile != "auto")
                {
                    if (st.PreferredProfile.StartsWith("sub_auto_"))
                    {
                        pinTag = " \u2022 автоподбор";
                    }
                    else
                    {
                        pinTag = (st.PreferredProfile == st.ActiveProfile)
                            ? " \u2022 закреплён"
                            : " \u2022 резерв (аварийно)";
                    }
                }
                string heroSub = _destCity + " \u2022 " + profLabel + pinTag;
                if (_lastHeroVisualState != "on")
                {
                    _lastHeroVisualState = "on";
                    SetHeroDotPulse(false);
                    SetHeroVisualTheme("on", "VPN активен \u2022 Нажмите, чтобы выключить", "#7C9E89", "#A8C4B2",
                        "#7C9E89", "#1E2722", "#7C9E89");

                    _statusTitle.Text = "Подключено";
                    _statusTitle.Foreground = BrushFromHex("#DEDAD2");
                    if (_pingPill != null) _pingPill.BorderBrush = BrushFromHex("#3B5244");
                }
                if (heroSub != _lastHeroSub)
                {
                    _lastHeroSub = heroSub;
                    _statusSub.Text = heroSub;
                    _statusSub.ToolTip = _vpnServerHost;
                }
                if (IsWindowActivelyShown())
                {
                    string upStr = FormatUptime(st.UptimeSec);
                    WpfBrush upFg = BrushFromHex("#DEDAD2");
                    if (_uptimeText.Text != upStr) _uptimeText.Text = upStr;
                    if (!object.ReferenceEquals(_uptimeText.Foreground, upFg)) _uptimeText.Foreground = upFg;

                    string pingStr = (st.LatencyMs > 0) ? (st.LatencyMs + " мс") : "\u2014";
                    WpfBrush pingFg = (st.LatencyMs > 0)
                        ? ((st.LatencyMs <= 220) ? BrushFromHex("#A8C4B2") : BrushFromHex("#C2A679"))
                        : BrushFromHex("#6E7278");
                    if (_pingText.Text != pingStr) _pingText.Text = pingStr;
                    if (!object.ReferenceEquals(_pingText.Foreground, pingFg)) _pingText.Foreground = pingFg;

                    UpdateTrafficDisplay(st.TrafficDownBytes, st.TrafficUpBytes);
                }

                bool highPing = (st.LatencyMs >= 1000);
                string desiredTrayMode = highPing ? "on_warn" : "on";
                string hotkeySuffix = _hotkeyEnabled ? " (Ctrl+Alt+V)" : "";
                string desiredToggleText = "Выключить VPN" + hotkeySuffix;
                string desiredTip = highPing
                    ? string.Format("UnityMesh VPN \u2022 Медленно ({0} мс)", st.LatencyMs)
                    : ((st.LatencyMs > 0)
                        ? string.Format("UnityMesh VPN \u2022 Подкл. ({0} мс)", st.LatencyMs)
                        : ("UnityMesh VPN \u2022 Подкл. (" + _nodeLabel + ")"));
                if (desiredTip.Length > 63) desiredTip = desiredTip.Substring(0, 63);

                if (_trayIcon != null)
                {
                    if (_lastTrayMode != desiredTrayMode)
                    {
                        _lastTrayMode = desiredTrayMode;
                        _trayIcon.Icon = highPing ? _icoWarn : _icoOn;
                        _trayToggleItem.Enabled = true;
                        _trayReconnectItem.Enabled = true;
                    }
                    if (_trayToggleItem.Text != desiredToggleText) _trayToggleItem.Text = desiredToggleText;
                    if (_lastTrayTooltip != desiredTip)
                    {
                        _lastTrayTooltip = desiredTip;
                        _trayIcon.Text = desiredTip;
                    }
                    if (_trayChannelMenu != null)
                    {
                        _trayChannelMenu.Enabled = true;
                        string curChTray = string.IsNullOrEmpty(st.PreferredProfile) ? "auto" : st.PreferredProfile;
                        string chShort = FormatPreferredProfileShort(curChTray, st).Replace(" \u25BE", "");
                        string wantChTitle = "Канал: " + chShort;
                        if (_trayChannelMenu.Text != wantChTitle) _trayChannelMenu.Text = wantChTitle;
                        foreach (KeyValuePair<string, WinForms.ToolStripMenuItem> kv in _trayChannelItems)
                        {
                            if (kv.Value.Checked != (kv.Key == curChTray)) kv.Value.Checked = (kv.Key == curChTray);
                        }
                    }
                    if (_trayFullVpnItem != null)
                    {
                        _trayFullVpnItem.Enabled = true;
                        if (_trayFullVpnItem.Checked != st.FullVpn) _trayFullVpnItem.Checked = st.FullVpn;
                    }
                    if (_trayBypassRuItem != null)
                    {
                        _trayBypassRuItem.Enabled = true;
                        if (_trayBypassRuItem.Checked != st.BypassRu) _trayBypassRuItem.Checked = st.BypassRu;
                    }
                }
            }
            else if (st.Starting)
            {
                ResetTrafficDisplay();
                if (_lastHeroVisualState != "starting")
                {
                    _lastHeroVisualState = "starting";
                    SetHeroDotPulse(true);
                    SetHeroVisualTheme("starting", "Подключаемся...", "#C2A679", "#D8C3A0",
                        "#C2A679", "#26211A", "#C2A679");

                    _statusTitle.Text = "Подключаемся...";
                    _statusTitle.Foreground = BrushFromHex("#D8C3A0");
                    _lastHeroSub = "";
                    _statusSub.Text = "Запуск службы и выбор быстрого канала...";
                    _statusSub.ToolTip = null;
                    if (_pingPill != null) _pingPill.BorderBrush = BrushFromHex("#282B30");
                }
                string startUp = "Запуск...";
                WpfBrush startFg = BrushFromHex("#D8C3A0");
                if (_uptimeText.Text != startUp) _uptimeText.Text = startUp;
                if (!object.ReferenceEquals(_uptimeText.Foreground, startFg)) _uptimeText.Foreground = startFg;
                WpfBrush startDashFg = BrushFromHex("#6E7278");
                if (_pingText.Text != "\u2014") _pingText.Text = "\u2014";
                if (!object.ReferenceEquals(_pingText.Foreground, startDashFg)) _pingText.Foreground = startDashFg;

                if (_trayIcon != null && _lastTrayMode != "starting")
                {
                    _lastTrayMode = "starting";
                    _trayIcon.Icon = _icoWarn;
                    _lastTrayTooltip = "UnityMesh VPN \u2022 Подключение...";
                    _trayIcon.Text = _lastTrayTooltip;
                    _trayToggleItem.Text = "Подключаемся...";
                    _trayToggleItem.Enabled = false;
                    _trayReconnectItem.Enabled = false;
                    if (_trayChannelMenu != null) _trayChannelMenu.Enabled = false;
                    if (_trayFullVpnItem != null) _trayFullVpnItem.Enabled = false;
                    if (_trayBypassRuItem != null) _trayBypassRuItem.Enabled = false;
                }
            }
            else
            {
                ResetTrafficDisplay();
                if (_lastHeroVisualState != "off")
                {
                    _lastHeroVisualState = "off";
                    SetHeroDotPulse(false);
                    SetHeroVisualTheme("off", "Включить VPN", "#5E626A", "#8E9299",
                        "#5E626A", "#202327", "#3A3F47");

                    _statusTitle.Text = "Отключено";
                    _statusTitle.Foreground = BrushFromHex("#DEDAD2");
                    _lastHeroSub = "";
                    _statusSub.Text = "Xray и Sing-Box остановлены \u2022 прямой режим";
                    _statusSub.ToolTip = null;
                    if (_pingPill != null) _pingPill.BorderBrush = BrushFromHex("#282B30");
                }
                string offUp = "Остановлен";
                WpfBrush offFg = BrushFromHex("#8E9299");
                if (_uptimeText.Text != offUp) _uptimeText.Text = offUp;
                if (!object.ReferenceEquals(_uptimeText.Foreground, offFg)) _uptimeText.Foreground = offFg;

                WpfBrush dashFg = BrushFromHex("#6E7278");
                if (_pingText.Text != "\u2014") _pingText.Text = "\u2014";
                if (!object.ReferenceEquals(_pingText.Foreground, dashFg)) _pingText.Foreground = dashFg;

                string hotkeySuffixOff = _hotkeyEnabled ? " (Ctrl+Alt+V)" : "";
                string desiredOffText = "Включить VPN" + hotkeySuffixOff;
                if (_trayIcon != null)
                {
                    if (_lastTrayMode != "off")
                    {
                        _lastTrayMode = "off";
                        _trayIcon.Icon = _icoOff;
                        _lastTrayTooltip = "UnityMesh VPN \u2014 Отключено";
                        _trayIcon.Text = _lastTrayTooltip;
                        _trayToggleItem.Enabled = true;
                        _trayReconnectItem.Enabled = true;
                    }
                    if (_trayToggleItem.Text != desiredOffText) _trayToggleItem.Text = desiredOffText;
                    if (_trayChannelMenu != null)
                    {
                        _trayChannelMenu.Enabled = true;
                        string curChTrayOff = string.IsNullOrEmpty(st.PreferredProfile) ? "auto" : st.PreferredProfile;
                        string chShortOff = FormatPreferredProfileShort(curChTrayOff, st).Replace(" \u25BE", "");
                        string wantChTitleOff = "Канал: " + chShortOff;
                        if (_trayChannelMenu.Text != wantChTitleOff) _trayChannelMenu.Text = wantChTitleOff;
                        foreach (KeyValuePair<string, WinForms.ToolStripMenuItem> kv in _trayChannelItems)
                        {
                            if (kv.Value.Checked != (kv.Key == curChTrayOff)) kv.Value.Checked = (kv.Key == curChTrayOff);
                        }
                    }
                    if (_trayFullVpnItem != null)
                    {
                        _trayFullVpnItem.Enabled = true;
                        if (_trayFullVpnItem.Checked != st.FullVpn) _trayFullVpnItem.Checked = st.FullVpn;
                    }
                    if (_trayBypassRuItem != null)
                    {
                        _trayBypassRuItem.Enabled = true;
                        if (_trayBypassRuItem.Checked != st.BypassRu) _trayBypassRuItem.Checked = st.BypassRu;
                    }
                }
            }

            if (_gamesLbl != null) _gamesLbl.Text = st.FullVpn ? "Все приложения" : "Игры напрямую";
            if (st.FullVpn)
            {
                if (st.VpnEnabled)
                {
                    SetBadge(_gamesBadge, _gamesBadgeText, "Через VPN \u2022 Full TUN", "#202B25", "#A8C4B2");
                }
                else
                {
                    SetBadge(_gamesBadge, _gamesBadgeText, "Полный VPN (выкл)", "#202327", "#8E9299");
                }
            }
            else if (string.IsNullOrEmpty(st.DefaultRouteIface))
            {
                SetBadge(_gamesBadge, _gamesBadgeText, "Нет маршрута", "#29231B", "#D8C3A0");
            }
            else if (!IsVpnInterface(st.DefaultRouteIface))
            {
                SetBadge(_gamesBadge, _gamesBadgeText, "Напрямую \u2022 " + st.DefaultRouteIface, "#202B25", "#A8C4B2");
            }
            else
            {
                SetBadge(_gamesBadge, _gamesBadgeText, "Маршрут: " + st.DefaultRouteIface, "#29231B", "#D8C3A0");
            }

            RebuildAppsList(st);
        }

        private static void SetBadge(Border border, TextBlock text, string label, string bgHex, string fgHex)
        {
            if (text.Text != label) text.Text = label;
            WpfBrush bg = BrushFromHex(bgHex);
            if (!object.ReferenceEquals(border.Background, bg)) border.Background = bg;
            WpfBrush fg = BrushFromHex(fgHex);
            if (!object.ReferenceEquals(text.Foreground, fg)) text.Foreground = fg;
        }

        private void ResetTrafficDisplay()
        {
            _hasPrevTrafficSample = false;
            _prevDownBytes = 0;
            _prevUpBytes = 0;
            _prevTrafficSampleTicks = 0;
            if (_trafficSpeedText != null)
            {
                string zeroSpd = "\u2193 0 Кбит/с\n\u2191 0 Кбит/с";
                if (_trafficSpeedText.Text != zeroSpd) _trafficSpeedText.Text = zeroSpd;
                if (_trafficSpeedText.ToolTip != null) _trafficSpeedText.ToolTip = null;
                WpfBrush muted = BrushFromHex("#6E7278");
                if (!object.ReferenceEquals(_trafficSpeedText.Foreground, muted)) _trafficSpeedText.Foreground = muted;
            }
            if (_trafficTotalText != null && _trafficTotalText.Text != "0 МБ")
            {
                _trafficTotalText.Text = "0 МБ";
            }
        }

        private void UpdateTrafficDisplay(long downBytes, long upBytes)
        {
            if (_trafficSpeedText == null || _trafficTotalText == null) return;
            if (downBytes < 0 || upBytes < 0) return;

            long nowTicks = DateTime.UtcNow.Ticks;
            double downBps = 0.0;
            double upBps = 0.0;
            if (_hasPrevTrafficSample && downBytes >= _prevDownBytes && upBytes >= _prevUpBytes)
            {
                double dt = (nowTicks - _prevTrafficSampleTicks) / 10000000.0;
                if (dt >= 0.25)
                {
                    downBps = (downBytes - _prevDownBytes) / dt;
                    upBps = (upBytes - _prevUpBytes) / dt;
                }
            }
            _hasPrevTrafficSample = true;
            _prevDownBytes = downBytes;
            _prevUpBytes = upBytes;
            _prevTrafficSampleTicks = nowTicks;

            string downStr = FormatSpeed(downBps);
            string upStr = FormatSpeed(upBps);
            string spdStr = string.Format("\u2193 {0}\n\u2191 {1}", downStr, upStr);
            if (_trafficSpeedText.Text != spdStr)
            {
                _trafficSpeedText.Text = spdStr;
                _trafficSpeedText.ToolTip = string.Format("\u2193 {0}  \u2022  \u2191 {1}", downStr, upStr);
            }
            WpfBrush spdFg = ((downBps + upBps) > 4096.0) ? BrushFromHex("#A8C4B2") : BrushFromHex("#DEDAD2");
            if (!object.ReferenceEquals(_trafficSpeedText.Foreground, spdFg)) _trafficSpeedText.Foreground = spdFg;

            string totStr = FormatBytes(downBytes + upBytes);
            if (_trafficTotalText.Text != totStr) _trafficTotalText.Text = totStr;
        }

        private static string FormatUptime(int totalSec)
        {
            if (totalSec < 0) totalSec = 0;
            TimeSpan ts = TimeSpan.FromSeconds(totalSec);
            if (ts.TotalHours >= 1.0)
            {
                return string.Format("{0:D2}:{1:D2}:{2:D2}", (int)ts.TotalHours, ts.Minutes, ts.Seconds);
            }
            return string.Format("{0:D2}:{1:D2}:{2:D2}", ts.Hours, ts.Minutes, ts.Seconds);
        }

        private void SetTransitioningState(string title, string sub, bool showRoute)
        {
            _actionInFlight = true;
            _lastHeroVisualState = "transition";
            _powerButton.IsEnabled = false;
            if (_swFullVpn != null) _swFullVpn.IsEnabled = false;
            if (_swBypassRu != null) _swBypassRu.IsEnabled = false;
            if (_homeChannelBtn != null) _homeChannelBtn.IsEnabled = false;
            if (_domainsBtn != null) _domainsBtn.IsEnabled = false;
            if (_subsBtn != null) _subsBtn.IsEnabled = false;
            _reconnectBtn.IsEnabled = false;
            if (_repairBtn != null) _repairBtn.IsEnabled = false;
            _rescanBrowsersBtn.IsEnabled = false;
            _addAppBtn.IsEnabled = false;

            string accentHex = showRoute ? "#C2A679" : "#8E9299";
            string strokeHex = showRoute ? "#D8C3A0" : "#B8BCC4";
            string ringBgHex = showRoute ? "#26211A" : "#212429";
            string ringBdHex = showRoute ? "#C2A679" : "#5A606A";
            string pillBdHex = showRoute ? "#544632" : "#343942";

            SetHeroVisualTheme(showRoute ? "transition_on" : "transition_off", title, accentHex, strokeHex,
                accentHex, ringBgHex, ringBdHex);
            SetHeroDotPulse(true);

            _statusTitle.Text = title;
            _statusTitle.Foreground = BrushFromHex(strokeHex);
            _lastHeroSub = "";
            _statusSub.Text = sub;
            _statusSub.ToolTip = null;
            _uptimeText.Text = "...";
            _uptimeText.Foreground = BrushFromHex(strokeHex);
            _pingText.Text = "...";
            _pingText.Foreground = BrushFromHex(strokeHex);
            if (_pingPill != null) _pingPill.BorderBrush = BrushFromHex(pillBdHex);

            if (_trayIcon != null && _lastTrayMode != "transition")
            {
                _lastTrayMode = "transition";
                _trayIcon.Icon = _icoWarn;
                _trayToggleItem.Enabled = false;
                _trayReconnectItem.Enabled = false;
                if (_trayChannelMenu != null) _trayChannelMenu.Enabled = false;
                if (_trayFullVpnItem != null) _trayFullVpnItem.Enabled = false;
                if (_trayBypassRuItem != null) _trayBypassRuItem.Enabled = false;
            }
        }

        private void RunActionPost(string path, string jsonBody, string title, string sub)
        {
            if (_actionInFlight || _exiting || _allowClose) return;
            Interlocked.Increment(ref _statusEpoch);
            bool showRoute = (path == "/vpn/on" || path == "/vpn/reconnect")
                ? true
                : ((path == "/vpn/off") ? false : (_lastStatus != null && _lastStatus.VpnEnabled));
            bool isServerSwitchAction = ((path == "/config/profile" || path == "/config/reselect" || path == "/vpn/reconnect") && _lastStatus != null && _lastStatus.VpnEnabled && IsWindowActivelyShown());
            if (isServerSwitchAction)
            {
                _switchRequestedByAction = true;
                StartRetractToOriginForSwitch();
            }
            SetTransitioningState(title, sub, showRoute);
            Task.Factory.StartNew(delegate()
            {
                return CallDaemonApi("POST", path, jsonBody, 55000);
            }).ContinueWith(delegate(Task<DaemonStatus> t)
            {
                this.Dispatcher.BeginInvoke(new Action(delegate()
                {
                    _actionInFlight = false;
                    SetHeroDotPulse(false);
                    if (_allowClose) return;
                    DaemonStatus st = (t.Exception == null) ? t.Result : new DaemonStatus();
                    bool hadOnline = (_lastStatus != null && _lastStatus.Online);
                    if (!st.Online || !st.VpnEnabled)
                    {
                        _switchRequestedByAction = false;
                        _mapRetractHoldAtOrigin = false;
                    }
                    ApplyStatus(st);
                    if (!st.Online && !_allowClose)
                    {
                        if (hadOnline && _lastStatus != null && _lastStatus.Online && _diagText != null)
                        {
                            _diagText.Text = "Служба не ответила на команду \u2014 проверяем состояние...";
                            _diagText.Foreground = BrushFromHex("#C2A679");
                        }
                        DispatcherTimer retryTimer = new DispatcherTimer();
                        retryTimer.Interval = TimeSpan.FromMilliseconds(1500);
                        retryTimer.Tick += delegate
                        {
                            retryTimer.Stop();
                            if (!_allowClose && !_actionInFlight)
                            {
                                PollStatusAsync();
                            }
                        };
                        retryTimer.Start();
                    }
                }));
            });
        }

        private void RebuildTrayChannelMenu()
        {
            if (_trayChannelMenu == null) return;
            _trayChannelItems.Clear();
            WinForms.ToolStripItem[] oldItems = new WinForms.ToolStripItem[_trayChannelMenu.DropDownItems.Count];
            _trayChannelMenu.DropDownItems.CopyTo(oldItems, 0);
            _trayChannelMenu.DropDownItems.Clear();
            foreach (WinForms.ToolStripItem oldIt in oldItems)
            {
                try { oldIt.Dispose(); } catch { }
            }

            WinForms.ToolStripMenuItem autoItem = new WinForms.ToolStripMenuItem("Авто (все подписки)");
            autoItem.Click += delegate
            {
                Dispatcher.BeginInvoke(new Action(delegate()
                {
                    if (_exiting || _allowClose || _actionInFlight || _lastStatus == null || !_lastStatus.Online) return;
                    RunActionPost("/config/profile", "{\"profile\":\"auto\"}", "Автоподбор...", "Подбираем самый быстрый сервер...");
                }));
            };
            _trayChannelItems["auto"] = autoItem;
            _trayChannelMenu.DropDownItems.Add(autoItem);

            WinForms.ToolStripMenuItem reselectItem = new WinForms.ToolStripMenuItem("Подобрать другой быстрый сервер");
            reselectItem.Click += delegate
            {
                Dispatcher.BeginInvoke(new Action(delegate()
                {
                    if (_exiting || _allowClose || _actionInFlight || _lastStatus == null || !_lastStatus.Online || !_lastStatus.VpnEnabled || _lastStatus.TotalNodes <= 1) return;
                    RunActionPost("/config/reselect", "{\"exclude_current\":true}", "Переподбор...", "Ищем другой быстрый сервер...");
                }));
            };
            _trayChannelMenu.DropDownItems.Add(reselectItem);

            if (_cachedSubs != null && _cachedSubs.Count > 0)
            {
                _trayChannelMenu.DropDownItems.Add(new WinForms.ToolStripSeparator());
                foreach (SubscriptionItem sItem in _cachedSubs)
                {
                    if (sItem == null || sItem.Nodes.Count == 0) continue;
                    string autoSubId = "sub_auto_" + sItem.Id;
                    string sName = string.IsNullOrWhiteSpace(sItem.Name) ? "Подписка" : sItem.Name.Trim();
                    WinForms.ToolStripMenuItem si = new WinForms.ToolStripMenuItem("Подписка: " + sName);
                    si.Click += delegate
                    {
                        Dispatcher.BeginInvoke(new Action(delegate()
                        {
                            if (_exiting || _allowClose || _actionInFlight || _lastStatus == null || !_lastStatus.Online) return;
                            string payload = "{\"profile\":\"" + EscapeJson(autoSubId) + "\"}";
                            RunActionPost("/config/profile", payload, "Подписка...", "Умный автоподбор лучшего сервера...");
                        }));
                    };
                    _trayChannelItems[autoSubId] = si;
                    _trayChannelMenu.DropDownItems.Add(si);
                }
            }

            _trayChannelMenu.DropDownItems.Add(new WinForms.ToolStripSeparator());
            WinForms.ToolStripMenuItem manageItem = new WinForms.ToolStripMenuItem("Подписки и серверы...");
            manageItem.Click += delegate
            {
                Dispatcher.BeginInvoke(new Action(delegate()
                {
                    if (_exiting || _allowClose || _lastStatus == null || !_lastStatus.Online) return;
                    ShowAndActivate();
                    SubsBtn_Click(this, new RoutedEventArgs());
                }));
            };
            _trayChannelMenu.DropDownItems.Add(manageItem);
        }
    }
}
