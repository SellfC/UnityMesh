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
    public class AppEntry
    {
        public string Id;
        public string Name;
        public string Exe;
        public string Mode;
        public int Port;
        public int HttpPort;
        public bool Enabled;
        public bool Builtin;
        public string Domains;
    }

    public class DaemonStatus
    {
        public bool Online;
        public bool Starting;
        public bool VpnEnabled;
        public bool DiscordTunEnabled;
        public bool AutostartVpn;
        public bool BypassRu = true;
        public bool FullVpn = false;
        public bool AiProxyEnabled = true;
        public bool AiProxyRunning;
        public int AiProxyPort = 10892;
        public string AiProxyProfile = "xhttp-443";
        public bool XrayRunning;
        public string XrayMode;
        public bool SingboxRunning;
        public bool SocksListening;
        public bool TunUp;
        public int TunMetric;
        public string DefaultRouteIface;
        public bool NrptActive;
        public int UptimeSec;
        public string ActiveProfile;
        public string ActiveProfileLabel;
        public int ActivePort;
        public string PreferredProfile = "auto";
        public int LatencyMs = -1;
        public string ServerHost;
        public List<string> CustomDirectDomains;
        public List<string> CustomProxyDomains;
        public List<AppEntry> Apps;
        public long TrafficDownBytes = -1;
        public long TrafficUpBytes = -1;
        public int SubscriptionsCount;

        public DaemonStatus()
        {
            CustomDirectDomains = new List<string>();
            CustomProxyDomains = new List<string>();
            Apps = new List<AppEntry>();
        }
    }

    public class SubNodeItem
    {
        public string Id = "";
        public string Key = "";
        public string Name = "";
        public string Scheme = "";
        public string Host = "";
        public int Port;
        public string Country = "";
        public bool IsRu;
        public int RttMs = -1;
    }

    public class SubscriptionItem
    {
        public string Id = "";
        public string Name = "";
        public string UrlMasked = "";
        public string UpdatedAt = "";
        public int ExcludedCount;
        public int TotalCount;
        public List<SubNodeItem> Nodes = new List<SubNodeItem>();
    }

    public class DiscoveredApp
    {
        public string Name;
        public string ExePath;
        public string Mode;

        public override string ToString()
        {
            return Name + "  (" + System.IO.Path.GetFileName(ExePath) + ")";
        }
    }

    public class AddAppDialog : Window
    {
        private WpfComboBox _quickCombo;
        private WpfTextBox _pathBox;
        private WpfTextBox _nameBox;
        private WpfTextBox _domainsBox;
        private TextBlock _modeHint;
        private TextBlock _errorText;
        private List<DiscoveredApp> _discovered;
        private string _lastAutoDomains = "";
        private string _lastScannedExe = "";

        public string ResultName;
        public string ResultExe;
        public string ResultMode;
        public string ResultDomains;

        public AddAppDialog(Window owner, List<AppEntry> existingApps, ControlTemplate flatBtnTemplate)
        {
            this.Owner = owner;
            this.Title = "Добавить программу";
            this.Width = 430;
            this.SizeToContent = SizeToContent.Height;
            this.ResizeMode = ResizeMode.NoResize;
            this.WindowStyle = WindowStyle.None;
            this.AllowsTransparency = true;
            this.Background = WpfBrushes.Transparent;
            this.WindowStartupLocation = WindowStartupLocation.CenterOwner;
            this.FontFamily = new System.Windows.Media.FontFamily("Segoe UI");

            _discovered = DiscoverCandidateApps(existingApps);

            Border outer = new Border();
            outer.Padding = new Thickness(4);
            outer.Background = WpfBrushes.Transparent;

            StackPanel dialogHost;
            Border card = MainWindow.CreateNordicDialogCard(out dialogHost);
            StackPanel stack = new StackPanel();
            stack.Margin = new Thickness(18, 14, 18, 16);
            dialogHost.Children.Add(stack);

            // Title bar
            Grid hdr = new Grid();
            hdr.Background = WpfBrushes.Transparent;
            hdr.MouseLeftButtonDown += delegate(object sender, MouseButtonEventArgs e)
            {
                if (e.ChangedButton == MouseButton.Left) this.DragMove();
            };
            hdr.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            hdr.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

            TextBlock title = new TextBlock();
            title.Text = "Добавить программу в VPN";
            title.Foreground = MainWindow.BrushFromHex("#DEDAD2");
            title.FontSize = 15;
            title.FontWeight = FontWeights.SemiBold;
            title.VerticalAlignment = VerticalAlignment.Center;
            Grid.SetColumn(title, 0);

            WpfButton xBtn = MainWindow.CreateDialogCloseButton();
            xBtn.Click += delegate { this.DialogResult = false; };
            Grid.SetColumn(xBtn, 1);

            hdr.Children.Add(title);
            hdr.Children.Add(xBtn);
            stack.Children.Add(hdr);

            // Quick picker
            stack.Children.Add(CreateFieldLabel("Быстрый выбор (запущенные и установленные)"));
            _quickCombo = new WpfComboBox();
            _quickCombo.Margin = new Thickness(0, 4, 0, 10);
            _quickCombo.Height = 30;
            _quickCombo.FontSize = 12;
            _quickCombo.Items.Add("— Выберите из списка или укажите .exe ниже —");
            foreach (DiscoveredApp d in _discovered)
            {
                _quickCombo.Items.Add(d);
            }
            _quickCombo.SelectedIndex = 0;
            _quickCombo.SelectionChanged += QuickCombo_SelectionChanged;
            stack.Children.Add(_quickCombo);

            // Exe path + Browse
            stack.Children.Add(CreateFieldLabel("Путь к программе (.exe)"));
            Grid pathGrid = new Grid();
            pathGrid.Margin = new Thickness(0, 4, 0, 10);
            pathGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            pathGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(8) });
            pathGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

            _pathBox = CreateDarkTextBox();
            _pathBox.TextChanged += delegate { UpdateAutoModeHint(false); };
            Grid.SetColumn(_pathBox, 0);

            WpfButton browseBtn = new WpfButton();
            browseBtn.Template = flatBtnTemplate;
            browseBtn.Content = new TextBlock { Text = "Обзор...", Foreground = MainWindow.BrushFromHex("#DEDAD2"), FontSize = 12 };
            browseBtn.Background = MainWindow.BrushFromHex("#202327");
            browseBtn.BorderBrush = MainWindow.BrushFromHex("#2E333B");
            browseBtn.BorderThickness = new Thickness(1);
            browseBtn.Padding = new Thickness(12, 6, 12, 6);
            browseBtn.Cursor = System.Windows.Input.Cursors.Hand;
            browseBtn.Click += BrowseBtn_Click;
            Grid.SetColumn(browseBtn, 2);

            pathGrid.Children.Add(_pathBox);
            pathGrid.Children.Add(browseBtn);
            stack.Children.Add(pathGrid);

            // Display name
            stack.Children.Add(CreateFieldLabel("Название"));
            _nameBox = CreateDarkTextBox();
            _nameBox.Margin = new Thickness(0, 4, 0, 10);
            stack.Children.Add(_nameBox);

            // Optional domains
            stack.Children.Add(CreateFieldLabel("Домены для Mini-TUN (необязательно, через запятую)"));
            _domainsBox = CreateDarkTextBox();
            _domainsBox.Margin = new Thickness(0, 4, 0, 4);
            stack.Children.Add(_domainsBox);

            TextBlock domSub = new TextBlock();
            domSub.Text = "Например: chatgpt.com, twitch.tv — если программа игнорирует прокси";
            domSub.Foreground = MainWindow.BrushFromHex("#8E9299");
            domSub.FontSize = 10.8;
            domSub.Margin = new Thickness(0, 0, 0, 10);
            stack.Children.Add(domSub);

            // Auto-detected mode banner
            Border modeBox = new Border();
            modeBox.Background = MainWindow.BrushFromHex("#202327");
            modeBox.BorderBrush = MainWindow.BrushFromHex("#282B30");
            modeBox.BorderThickness = new Thickness(1);
            modeBox.CornerRadius = new CornerRadius(10);
            modeBox.Padding = new Thickness(10, 7, 10, 7);
            modeBox.Margin = new Thickness(0, 0, 0, 10);
            _modeHint = new TextBlock();
            _modeHint.Text = "Выберите .exe — способ проксирования определится автоматически";
            _modeHint.Foreground = MainWindow.BrushFromHex("#A8C4B2");
            _modeHint.FontSize = 11.2;
            _modeHint.TextWrapping = TextWrapping.Wrap;
            modeBox.Child = _modeHint;
            stack.Children.Add(modeBox);

            _errorText = new TextBlock();
            _errorText.Foreground = MainWindow.BrushFromHex("#D4A19C");
            _errorText.FontSize = 11.5;
            _errorText.Visibility = Visibility.Collapsed;
            _errorText.Margin = new Thickness(0, 0, 0, 8);
            stack.Children.Add(_errorText);

            // Buttons
            Grid btnGrid = new Grid();
            btnGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            btnGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(8) });
            btnGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });

            WpfButton cancelBtn = new WpfButton();
            cancelBtn.Template = flatBtnTemplate;
            cancelBtn.Content = new TextBlock { Text = "Отмена", Foreground = MainWindow.BrushFromHex("#DEDAD2"), FontSize = 12.2 };
            cancelBtn.Background = MainWindow.BrushFromHex("#202327");
            cancelBtn.BorderBrush = MainWindow.BrushFromHex("#2E333B");
            cancelBtn.BorderThickness = new Thickness(1);
            cancelBtn.Padding = new Thickness(10, 8, 10, 8);
            cancelBtn.Cursor = System.Windows.Input.Cursors.Hand;
            cancelBtn.Click += delegate { this.DialogResult = false; };
            Grid.SetColumn(cancelBtn, 0);

            WpfButton addBtn = new WpfButton();
            addBtn.Template = flatBtnTemplate;
            addBtn.Content = new TextBlock { Text = "Добавить в VPN", Foreground = MainWindow.BrushFromHex("#A8C4B2"), FontSize = 12.2, FontWeight = FontWeights.SemiBold };
            addBtn.Background = MainWindow.BrushFromHex("#202B25");
            addBtn.BorderBrush = MainWindow.BrushFromHex("#3B5244");
            addBtn.BorderThickness = new Thickness(1);
            addBtn.Padding = new Thickness(10, 8, 10, 8);
            addBtn.Cursor = System.Windows.Input.Cursors.Hand;
            addBtn.Click += AddBtn_Click;
            Grid.SetColumn(addBtn, 2);

            btnGrid.Children.Add(cancelBtn);
            btnGrid.Children.Add(addBtn);
            stack.Children.Add(btnGrid);

            outer.Child = card;
            this.Content = outer;
        }

        private static TextBlock CreateFieldLabel(string text)
        {
            TextBlock tb = new TextBlock();
            tb.Text = text;
            tb.Foreground = MainWindow.BrushFromHex("#DEDAD2");
            tb.FontSize = 11.8;
            tb.FontWeight = FontWeights.Medium;
            tb.Margin = new Thickness(0, 6, 0, 0);
            return tb;
        }

        private static WpfTextBox CreateDarkTextBox()
        {
            WpfTextBox tb = new WpfTextBox();
            tb.Background = MainWindow.BrushFromHex("#141619");
            tb.Foreground = MainWindow.BrushFromHex("#DEDAD2");
            tb.CaretBrush = MainWindow.BrushFromHex("#7C9E89");
            tb.BorderBrush = MainWindow.BrushFromHex("#2E333B");
            tb.BorderThickness = new Thickness(1);
            tb.Padding = new Thickness(8, 5, 8, 5);
            tb.FontSize = 12;
            return tb;
        }

        private void QuickCombo_SelectionChanged(object sender, SelectionChangedEventArgs e)
        {
            DiscoveredApp sel = _quickCombo.SelectedItem as DiscoveredApp;
            if (sel != null)
            {
                _pathBox.Text = sel.ExePath;
                _nameBox.Text = sel.Name;
                UpdateAutoModeHint(true);
            }
        }

        private void BrowseBtn_Click(object sender, RoutedEventArgs e)
        {
            Microsoft.Win32.OpenFileDialog dlg = new Microsoft.Win32.OpenFileDialog();
            dlg.Title = "Выберите исполняемый файл программы";
            dlg.Filter = "Программы (*.exe)|*.exe|Все файлы (*.*)|*.*";
            dlg.CheckFileExists = true;
            if (dlg.ShowDialog(this) == true)
            {
                _pathBox.Text = dlg.FileName;
                if (string.IsNullOrWhiteSpace(_nameBox.Text))
                {
                    _nameBox.Text = InferDisplayName(dlg.FileName);
                }
                UpdateAutoModeHint(true);
            }
        }

        private static string ScanExeForEcosystemDomains(string exePath)
        {
            try
            {
                if (string.IsNullOrEmpty(exePath)) return "";
                string clean = exePath.Trim().Trim('"');
                if (clean.StartsWith(@"\\") || clean.StartsWith("//") || !File.Exists(clean)) return "";
                FileInfo fi = new FileInfo(clean);
                if (fi.Length <= 0 || fi.Length > 150L * 1024L * 1024L) return "";

                const int chunkSize = 65536;
                const int overlap = 256;
                byte[] buf = new byte[chunkSize + overlap];
                int tailLen = 0;
                long totalRead = 0;
                const long maxScan = 32L * 1024L * 1024L;

                using (FileStream fs = new FileStream(clean, FileMode.Open, FileAccess.Read, FileShare.ReadWrite))
                {
                    while (totalRead < maxScan)
                    {
                        int n = fs.Read(buf, tailLen, chunkSize);
                        if (n <= 0) break;
                        int totalLen = tailLen + n;
                        totalRead += n;
                        string txt = Encoding.ASCII.GetString(buf, 0, totalLen);

                        if (txt.IndexOf("api.spotify.com", StringComparison.OrdinalIgnoreCase) >= 0 ||
                            txt.IndexOf("apresolve.spotify.com", StringComparison.OrdinalIgnoreCase) >= 0 ||
                            txt.IndexOf("i.scdn.co", StringComparison.OrdinalIgnoreCase) >= 0)
                        {
                            return "spotify.com, scdn.co, spotifycdn.com, audio-ak-spotify-com.akamaized.net, lrclib.net";
                        }
                        if (txt.IndexOf("gateway.discord.gg", StringComparison.OrdinalIgnoreCase) >= 0 ||
                            txt.IndexOf("discordapp.com", StringComparison.OrdinalIgnoreCase) >= 0)
                        {
                            return "discord.com, discord.gg, discordapp.com, discordapp.net, discord.media, discordcdn.com, tenor.com";
                        }
                        if (txt.IndexOf("api.openai.com", StringComparison.OrdinalIgnoreCase) >= 0 ||
                            txt.IndexOf("chatgpt.com", StringComparison.OrdinalIgnoreCase) >= 0)
                        {
                            return "chatgpt.com, openai.com, oaistatic.com, oaiusercontent.com, auth0.com";
                        }
                        if (txt.IndexOf("api.anthropic.com", StringComparison.OrdinalIgnoreCase) >= 0 ||
                            txt.IndexOf("claude.ai", StringComparison.OrdinalIgnoreCase) >= 0)
                        {
                            return "claude.ai, anthropic.com";
                        }
                        if (txt.IndexOf("api.twitch.tv", StringComparison.OrdinalIgnoreCase) >= 0 ||
                            txt.IndexOf("jtvnw.net", StringComparison.OrdinalIgnoreCase) >= 0)
                        {
                            return "twitch.tv, ttvnw.net, jtvnw.net, twitchcdn.net";
                        }
                        if (txt.IndexOf("api.tidal.com", StringComparison.OrdinalIgnoreCase) >= 0)
                        {
                            return "tidal.com, tidalhifi.com";
                        }
                        if (txt.IndexOf("api.soundcloud.com", StringComparison.OrdinalIgnoreCase) >= 0)
                        {
                            return "soundcloud.com, sndcdn.com";
                        }
                        if (txt.IndexOf("api.deezer.com", StringComparison.OrdinalIgnoreCase) >= 0)
                        {
                            return "deezer.com, dzcdn.net";
                        }

                        if (totalLen >= overlap)
                        {
                            Buffer.BlockCopy(buf, totalLen - overlap, buf, 0, overlap);
                            tailLen = overlap;
                        }
                        else
                        {
                            tailLen = totalLen;
                        }
                    }
                }
            }
            catch { }
            return "";
        }

        private static string ResolvePresetDomains(string exePath, bool allowBinaryScan)
        {
            if (string.IsNullOrEmpty(exePath)) return "";
            string leaf = System.IO.Path.GetFileName(exePath.Trim().Trim('"')).ToLowerInvariant();
            if (leaf == "vesktop.exe" || leaf == "equibop.exe" || leaf == "legcord.exe" || leaf == "armcord.exe" || leaf == "dorion.exe" || leaf == "serein.exe" || leaf.Contains("serein") || leaf.Contains("discord"))
                return "discord.com, discord.gg, discordapp.com, discordapp.net, discord.media, discordcdn.com, tenor.com";
            if (leaf == "spotube.exe")
                return "spotify.com, scdn.co, spotifycdn.com, youtube.com, googlevideo.com, ytimg.com, music.youtube.com";
            if (leaf.Contains("spoti"))
                return "spotify.com, scdn.co, spotifycdn.com, audio-ak-spotify-com.akamaized.net, spotifast.rocks, lrclib.net";
            if (leaf == "youtubemusic.exe" || leaf == "youtube music.exe" || leaf.StartsWith("ytmdesktop"))
                return "youtube.com, music.youtube.com, googlevideo.com, ytimg.com, googleusercontent.com, googleapis.com";
            if (leaf == "cider.exe" || leaf == "applemusic.exe")
                return "apple.com, mzstatic.com";
            if (leaf == "tidal.exe")
                return "tidal.com, tidalhifi.com";
            if (leaf == "deezer.exe")
                return "deezer.com, dzcdn.net";
            if (leaf == "soundcloud.exe")
                return "soundcloud.com, sndcdn.com";
            if (leaf == "nuclear.exe")
                return "youtube.com, googlevideo.com, ytimg.com, soundcloud.com, bandcamp.com";
            if (leaf == "ayugram.exe" || leaf == "kotatogram.exe" || leaf == "unigram.exe" || leaf == "64gram.exe" || leaf == "materialgram.exe")
                return "telegram.org, t.me, telegra.ph, tdesktop.com, telesco.pe, telegram.me, tg.dev";
            if (leaf == "chatgpt.exe")
                return "chatgpt.com, openai.com, oaistatic.com, oaiusercontent.com, auth0.com";
            if (leaf == "claude.exe")
                return "claude.ai, anthropic.com";
            if (leaf == "notion.exe")
                return "notion.so, notion.site, notion-static.com";
            if (leaf == "twitch.exe")
                return "twitch.tv, ttvnw.net, jtvnw.net, twitchcdn.net";
            if (leaf == "slack.exe")
                return "slack.com, slack-edge.com, slack-imgs.com";
            if (leaf == "whatsapp.exe")
                return "whatsapp.com, whatsapp.net";
            if (leaf == "cursor.exe")
                return "cursor.sh, cursor.com, openai.com, anthropic.com, googleapis.com";
            return allowBinaryScan ? ScanExeForEcosystemDomains(exePath) : "";
        }

        private void UpdateAutoModeHint(bool allowBinaryScan)
        {
            string exe = _pathBox.Text.Trim();
            string curDom = _domainsBox.Text.Trim();
            bool shouldScan = allowBinaryScan && !string.Equals(_lastScannedExe, exe, StringComparison.OrdinalIgnoreCase);
            if (shouldScan) _lastScannedExe = exe;
            string preset = ResolvePresetDomains(exe, shouldScan);
            if (!string.IsNullOrEmpty(preset) && (string.IsNullOrEmpty(curDom) || curDom == _lastAutoDomains))
            {
                _lastAutoDomains = preset;
                _domainsBox.Text = preset;
            }
            else if (string.IsNullOrEmpty(preset) && curDom == _lastAutoDomains && !string.IsNullOrEmpty(_lastAutoDomains))
            {
                _lastAutoDomains = "";
                _domainsBox.Text = "";
            }

            if (string.IsNullOrEmpty(exe))
            {
                _modeHint.Text = "Выберите .exe — способ проксирования определится автоматически";
                return;
            }
            string mode = MainWindow.DetectAppMode(exe);
            if (mode == "serein_tun" || mode == "discord_tun")
            {
                _modeHint.Text = "Режим: Mini-TUN + WebRTC/UDP (голос и демка экрана) — домены, голосовые маршруты и прокси настроятся автоматически.";
            }
            else if (mode == "chromium_policy")
            {
                _modeHint.Text = "Режим: Авто-прокси браузера (политика Chromium) — работает автоматически при обычном запуске.";
            }
            else if (mode == "chromium_lnk")
            {
                _modeHint.Text = "Режим: Авто-ярлык браузера — прокси автоматически пропишется в ярлыках (или запуск кнопкой \u25B6).";
            }
            else if (mode == "chromium")
            {
                _modeHint.Text = "Режим: Chromium / Electron — ярлыки, WebView2 и Mini-TUN настроятся автоматически (если уже открыто — перезапустите 1 раз).";
            }
            else if (mode == "gecko")
            {
                _modeHint.Text = "Режим: Авто-прокси Firefox / Gecko — автоматическая настройка user.js на выделенный SOCKS5-порт.";
            }
            else
            {
                _modeHint.Text = "Режим: Авто-ярлык прокси + WebView2 + Mini-TUN — ярлыки, прокси-переменные и домены настроятся автоматически.";
            }
        }

        private void AddBtn_Click(object sender, RoutedEventArgs e)
        {
            string exe = _pathBox.Text.Trim().Trim('"');
            string name = _nameBox.Text.Trim();
            if (string.IsNullOrEmpty(exe))
            {
                _errorText.Text = "Укажите путь к .exe файлу программы.";
                _errorText.Visibility = Visibility.Visible;
                return;
            }
            if (string.IsNullOrEmpty(name))
            {
                name = InferDisplayName(exe);
            }
            ResultName = name;
            ResultExe = exe;
            ResultMode = MainWindow.DetectAppMode(exe);
            string domOut = _domainsBox.Text.Trim();
            if (string.IsNullOrEmpty(domOut))
            {
                domOut = ResolvePresetDomains(exe, !string.Equals(_lastScannedExe, exe, StringComparison.OrdinalIgnoreCase));
            }
            ResultDomains = domOut;
            this.DialogResult = true;
        }

        private static string InferDisplayName(string exePath)
        {
            try
            {
                if (File.Exists(exePath))
                {
                    FileVersionInfo fvi = FileVersionInfo.GetVersionInfo(exePath);
                    if (!string.IsNullOrWhiteSpace(fvi.ProductName) && fvi.ProductName.Length <= 32)
                    {
                        return fvi.ProductName.Trim();
                    }
                    if (!string.IsNullOrWhiteSpace(fvi.FileDescription) && fvi.FileDescription.Length <= 32)
                    {
                        return fvi.FileDescription.Trim();
                    }
                }
            }
            catch
            {
            }
            string file = System.IO.Path.GetFileNameWithoutExtension(exePath);
            if (string.IsNullOrEmpty(file)) return "Программа";
            return char.ToUpper(file[0]) + file.Substring(1);
        }

        private static List<DiscoveredApp> DiscoverCandidateApps(List<AppEntry> existingApps)
        {
            List<DiscoveredApp> list = new List<DiscoveredApp>();
            HashSet<string> seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
            HashSet<string> seenPaths = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
            HashSet<string> seenLabelLeaf = new HashSet<string>(StringComparer.OrdinalIgnoreCase);

            // Exclude already added apps and our own binary
            seen.Add("unitymeshvpn.exe");
            seen.Add("explorer.exe");
            seen.Add("applicationframehost.exe");
            seen.Add("textinputhost.exe");
            if (existingApps != null)
            {
                foreach (AppEntry a in existingApps)
                {
                    if (!string.IsNullOrEmpty(a.Exe))
                    {
                        seenPaths.Add(a.Exe.Trim().Trim('"'));
                        string exLeaf = System.IO.Path.GetFileName(a.Exe);
                        if (!string.Equals(exLeaf, "opera.exe", StringComparison.OrdinalIgnoreCase) &&
                            !string.Equals(exLeaf, "chrome.exe", StringComparison.OrdinalIgnoreCase))
                        {
                            seen.Add(exLeaf);
                        }
                    }
                }
            }

            string local = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
            string roaming = Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData);
            string pf = Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles);
            string pf86 = Environment.GetFolderPath(Environment.SpecialFolder.ProgramFilesX86);

            string[,] known = new string[,]
            {
                { "Microsoft Edge", System.IO.Path.Combine(pf86, @"Microsoft\Edge\Application\msedge.exe") },
                { "Google Chrome", System.IO.Path.Combine(pf, @"Google\Chrome\Application\chrome.exe") },
                { "Google Chrome", System.IO.Path.Combine(pf86, @"Google\Chrome\Application\chrome.exe") },
                { "Mozilla Firefox", System.IO.Path.Combine(pf, @"Mozilla Firefox\firefox.exe") },
                { "Brave Browser", System.IO.Path.Combine(pf, @"BraveSoftware\Brave-Browser\Application\brave.exe") },
                { "Opera GX", System.IO.Path.Combine(local, @"Programs\Opera GX\opera.exe") },
                { "Opera", System.IO.Path.Combine(local, @"Programs\Opera\opera.exe") },
                { "Vivaldi", System.IO.Path.Combine(local, @"Vivaldi\Application\vivaldi.exe") },
                { "Yandex Browser", System.IO.Path.Combine(local, @"Yandex\YandexBrowser\Application\browser.exe") },
                { "Telegram Desktop", System.IO.Path.Combine(roaming, @"Telegram Desktop\Telegram.exe") },
                { "Telegram Desktop", System.IO.Path.Combine(local, @"Telegram Desktop\Telegram.exe") },
                { "VS Code", System.IO.Path.Combine(local, @"Programs\Microsoft VS Code\Code.exe") },
                { "Obsidian", System.IO.Path.Combine(local, @"Programs\Obsidian\Obsidian.exe") },
                { "Serein", System.IO.Path.Combine(local, @"Programs\Serein\serein.exe") },
                { "Serein", System.IO.Path.Combine(pf, @"Serein\serein.exe") },
                { "Spotifast", System.IO.Path.Combine(local, @"Programs\Spotifast\spotifast.exe") },
                { "Vesktop", System.IO.Path.Combine(local, @"Programs\Vesktop\Vesktop.exe") },
                { "Equibop", System.IO.Path.Combine(local, @"Programs\Equibop\Equibop.exe") },
                { "Legcord", System.IO.Path.Combine(local, @"Programs\Legcord\Legcord.exe") },
                { "Spotube", System.IO.Path.Combine(local, @"Programs\Spotube\spotube.exe") },
                { "Cider", System.IO.Path.Combine(local, @"Programs\Cider\Cider.exe") },
                { "Tidal", System.IO.Path.Combine(local, @"TIDAL\TIDAL.exe") },
                { "ChatGPT", System.IO.Path.Combine(local, @"Programs\ChatGPT\ChatGPT.exe") },
                { "Claude", System.IO.Path.Combine(local, @"Programs\Claude\Claude.exe") },
                { "Cursor", System.IO.Path.Combine(local, @"Programs\cursor\Cursor.exe") },
                { "Notion", System.IO.Path.Combine(local, @"Programs\Notion\Notion.exe") },
                { "qBittorrent", System.IO.Path.Combine(pf, @"qBittorrent\qbittorrent.exe") }
            };

            for (int i = 0; i < known.GetLength(0); i++)
            {
                string label = known[i, 0];
                string p = known[i, 1];
                try
                {
                    if (File.Exists(p))
                    {
                        string leaf = System.IO.Path.GetFileName(p);
                        if (!seen.Contains(leaf) && seenPaths.Add(p) && seenLabelLeaf.Add(label + "|" + leaf))
                        {
                            list.Add(new DiscoveredApp { Name = label, ExePath = p, Mode = MainWindow.DetectAppMode(p) });
                        }
                    }
                }
                catch { }
            }

            try
            {
                Process[] procs = Process.GetProcesses();
                foreach (Process pr in procs)
                {
                    try
                    {
                        if (pr.MainWindowHandle == IntPtr.Zero) continue;
                        string p = pr.MainModule.FileName;
                        if (string.IsNullOrEmpty(p)) continue;
                        string leaf = System.IO.Path.GetFileName(p);
                        if (seenPaths.Add(p) && seen.Add(leaf))
                        {
                            list.Add(new DiscoveredApp
                            {
                                Name = InferDisplayName(p),
                                ExePath = p,
                                Mode = MainWindow.DetectAppMode(p)
                            });
                        }
                    }
                    catch { }
                    finally
                    {
                        try { pr.Dispose(); } catch { }
                    }
                }
            }
            catch { }

            string[,] discordRoots = new string[,]
            {
                { "Discord", System.IO.Path.Combine(local, "Discord"), "Discord.exe" },
                { "Discord PTB", System.IO.Path.Combine(local, "DiscordPTB"), "DiscordPTB.exe" },
                { "Discord Canary", System.IO.Path.Combine(local, "DiscordCanary"), "DiscordCanary.exe" }
            };
            for (int i = 0; i < discordRoots.GetLength(0); i++)
            {
                try
                {
                    string dLabel = discordRoots[i, 0];
                    string dRoot = discordRoots[i, 1];
                    string dExe = discordRoots[i, 2];
                    if (Directory.Exists(dRoot))
                    {
                        string[] appDirs = Directory.GetDirectories(dRoot, "app-*");
                        Array.Sort(appDirs, StringComparer.OrdinalIgnoreCase);
                        for (int j = appDirs.Length - 1; j >= 0; j--)
                        {
                            string cand = System.IO.Path.Combine(appDirs[j], dExe);
                            if (File.Exists(cand))
                            {
                                string leaf = System.IO.Path.GetFileName(cand);
                                if (!seen.Contains(leaf) && seenPaths.Add(cand) && seenLabelLeaf.Add(dLabel + "|" + leaf))
                                {
                                    list.Add(new DiscoveredApp { Name = dLabel, ExePath = cand, Mode = MainWindow.DetectAppMode(cand) });
                                }
                                break;
                            }
                        }
                    }
                }
                catch { }
            }

            return list;
        }
    }

    public class DomainRulesDialog : Window
    {
        private WpfTextBox _directBox;
        private WpfTextBox _proxyBox;
        private bool _targetProxy = true;
        private WpfButton _targetProxyBtn;
        private WpfButton _targetDirectBtn;
        private List<KeyValuePair<WpfButton, string>> _presetChips = new List<KeyValuePair<WpfButton, string>>();
        private ControlTemplate _flatBtnTemplate;
        private Func<string, string, string, int, string> _callDaemonRaw;
        private WpfButton _captureBtn;
        private Border _captureContainer;
        private StackPanel _captureListPanel;
        private DispatcherTimer _captureTimer;
        private volatile bool _capturing;
        private volatile bool _capturePollInFlight;
        private volatile bool _dialogClosed;

        public string ResultDirectText;
        public string ResultProxyText;

        public DomainRulesDialog(Window owner, List<string> currentDirect, List<string> currentProxy, ControlTemplate flatBtnTemplate, Func<string, string, string, int, string> callDaemonRaw = null)
        {
            _flatBtnTemplate = flatBtnTemplate;
            _callDaemonRaw = callDaemonRaw;
            this.Owner = owner;
            this.Title = "Исключения доменов";
            this.Width = 454;
            this.SizeToContent = SizeToContent.Height;
            this.ResizeMode = ResizeMode.NoResize;
            this.WindowStyle = WindowStyle.None;
            this.AllowsTransparency = true;
            this.Background = WpfBrushes.Transparent;
            this.WindowStartupLocation = WindowStartupLocation.CenterOwner;
            this.FontFamily = new System.Windows.Media.FontFamily("Segoe UI");

            Border outer = new Border();
            outer.Padding = new Thickness(4);
            outer.Background = WpfBrushes.Transparent;

            StackPanel dialogHost;
            Border card = MainWindow.CreateNordicDialogCard(out dialogHost);
            StackPanel stack = new StackPanel();
            stack.Margin = new Thickness(18, 14, 18, 16);
            dialogHost.Children.Add(stack);

            Grid hdr = new Grid();
            hdr.Background = WpfBrushes.Transparent;
            hdr.MouseLeftButtonDown += delegate(object sender, MouseButtonEventArgs e)
            {
                if (e.ChangedButton == MouseButton.Left) this.DragMove();
            };
            hdr.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            hdr.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

            TextBlock title = new TextBlock();
            title.Text = "Исключения доменов";
            title.Foreground = MainWindow.BrushFromHex("#DEDAD2");
            title.FontSize = 15;
            title.FontWeight = FontWeights.SemiBold;
            title.VerticalAlignment = VerticalAlignment.Center;
            Grid.SetColumn(title, 0);

            WpfButton xBtn = MainWindow.CreateDialogCloseButton();
            xBtn.Click += delegate { this.DialogResult = false; };
            Grid.SetColumn(xBtn, 1);

            hdr.Children.Add(title);
            hdr.Children.Add(xBtn);
            stack.Children.Add(hdr);

            // Quick Domain Presets
            Grid presetHdr = new Grid();
            presetHdr.Margin = new Thickness(0, 10, 0, 5);
            presetHdr.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            presetHdr.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

            TextBlock presetLbl = new TextBlock();
            presetLbl.Text = "Быстрые пресеты";
            presetLbl.Foreground = MainWindow.BrushFromHex("#8E9299");
            presetLbl.FontSize = 11.2;
            presetLbl.FontWeight = FontWeights.SemiBold;
            presetLbl.VerticalAlignment = VerticalAlignment.Center;
            Grid.SetColumn(presetLbl, 0);

            StackPanel targetWrap = new StackPanel();
            targetWrap.Orientation = WpfOrientation.Horizontal;
            _targetProxyBtn = CreateTargetPillButton("\u2192 Через VPN", flatBtnTemplate);
            _targetProxyBtn.Margin = new Thickness(0, 0, 5, 0);
            _targetProxyBtn.Click += delegate { _targetProxy = true; RefreshPresetVisuals(); };
            _targetDirectBtn = CreateTargetPillButton("\u2192 Напрямую", flatBtnTemplate);
            _targetDirectBtn.Click += delegate { _targetProxy = false; RefreshPresetVisuals(); };
            targetWrap.Children.Add(_targetProxyBtn);
            targetWrap.Children.Add(_targetDirectBtn);
            Grid.SetColumn(targetWrap, 1);

            presetHdr.Children.Add(presetLbl);
            presetHdr.Children.Add(targetWrap);
            stack.Children.Add(presetHdr);

            WrapPanel chipsPanel = new WrapPanel();
            chipsPanel.Margin = new Thickness(0, 0, 0, 6);
            string[,] presets = new string[,]
            {
                { "YouTube", "youtube.com, youtu.be, googlevideo.com, ytimg.com, ggpht.com" },
                { "Discord", "discord.com, discord.gg, discordapp.com, discordapp.net, discord.media, discordcdn.com" },
                { "AI", "chatgpt.com, openai.com, oaistatic.com, oaiusercontent.com, claude.ai, anthropic.com, cursor.com, cursor.sh, gemini.google.com" },
                { "Стриминг", "twitch.tv, ttvnw.net, jtvnw.net, netflix.com, nflxvideo.net, spotify.com, scdn.co" },
                { "Игры", "steampowered.com, steamcommunity.com, steamcontent.com, epicgames.com, ea.com, battle.net, riotgames.com" }
            };
            for (int i = 0; i < presets.GetLength(0); i++)
            {
                string label = presets[i, 0];
                string domCsv = presets[i, 1];
                WpfButton chip = new WpfButton();
                chip.Template = flatBtnTemplate;
                chip.Content = new TextBlock { Text = label, Foreground = MainWindow.BrushFromHex("#DEDAD2"), FontSize = 11, FontWeight = FontWeights.Medium };
                chip.Background = MainWindow.BrushFromHex("#202327");
                chip.BorderBrush = MainWindow.BrushFromHex("#2E333B");
                chip.BorderThickness = new Thickness(1);
                chip.Padding = new Thickness(9, 4, 9, 4);
                chip.Margin = new Thickness(0, 0, 6, 5);
                chip.Cursor = System.Windows.Input.Cursors.Hand;
                chip.ToolTip = domCsv;
                string capturedDoms = domCsv;
                chip.Click += delegate { TogglePresetDomains(capturedDoms); };
                _presetChips.Add(new KeyValuePair<WpfButton, string>(chip, domCsv));
                chipsPanel.Children.Add(chip);
            }
            stack.Children.Add(chipsPanel);

            if (_callDaemonRaw != null)
            {
                Grid capHdr = new Grid();
                capHdr.Margin = new Thickness(0, 2, 0, 5);
                capHdr.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
                capHdr.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

                TextBlock capLbl = new TextBlock();
                capLbl.Text = "Живой захват доменов";
                capLbl.Foreground = MainWindow.BrushFromHex("#8E9299");
                capLbl.FontSize = 11.2;
                capLbl.FontWeight = FontWeights.SemiBold;
                capLbl.VerticalAlignment = VerticalAlignment.Center;
                Grid.SetColumn(capLbl, 0);

                _captureBtn = new WpfButton();
                _captureBtn.Template = flatBtnTemplate;
                _captureBtn.Content = new TextBlock { Text = "\u25B6 Захват 30 с", Foreground = MainWindow.BrushFromHex("#A8C4B2"), FontSize = 10.6, FontWeight = FontWeights.SemiBold };
                _captureBtn.Background = MainWindow.BrushFromHex("#202327");
                _captureBtn.BorderBrush = MainWindow.BrushFromHex("#3B5244");
                _captureBtn.BorderThickness = new Thickness(1);
                _captureBtn.Padding = new Thickness(9, 3, 9, 3);
                _captureBtn.Cursor = System.Windows.Input.Cursors.Hand;
                _captureBtn.Click += delegate { ToggleDomainCapture(); };
                Grid.SetColumn(_captureBtn, 1);

                capHdr.Children.Add(capLbl);
                capHdr.Children.Add(_captureBtn);
                stack.Children.Add(capHdr);

                _captureContainer = new Border();
                _captureContainer.Background = MainWindow.BrushFromHex("#141619");
                _captureContainer.BorderBrush = MainWindow.BrushFromHex("#282B30");
                _captureContainer.BorderThickness = new Thickness(1);
                _captureContainer.CornerRadius = new CornerRadius(8);
                _captureContainer.Padding = new Thickness(6, 5, 6, 5);
                _captureContainer.Margin = new Thickness(0, 0, 0, 8);
                _captureContainer.Visibility = Visibility.Collapsed;

                ScrollViewer capScroll = new ScrollViewer();
                capScroll.MaxHeight = 135;
                capScroll.VerticalScrollBarVisibility = ScrollBarVisibility.Auto;
                _captureListPanel = new StackPanel();
                capScroll.Content = _captureListPanel;
                _captureContainer.Child = capScroll;
                stack.Children.Add(_captureContainer);
            }

            this.Closed += delegate
            {
                _dialogClosed = true;
                StopDomainCapture(true);
            };

            TextBlock directLbl = new TextBlock();
            directLbl.Text = "Всегда напрямую (без VPN)";
            directLbl.Foreground = MainWindow.BrushFromHex("#DEDAD2");
            directLbl.FontSize = 11.8;
            directLbl.FontWeight = FontWeights.Medium;
            directLbl.Margin = new Thickness(0, 4, 0, 0);
            stack.Children.Add(directLbl);

            _directBox = CreateMultilineDarkTextBox();
            _directBox.Text = (currentDirect != null && currentDirect.Count > 0) ? string.Join("\r\n", currentDirect.ToArray()) : "";
            _directBox.TextChanged += delegate { RefreshPresetVisuals(); };
            stack.Children.Add(_directBox);

            TextBlock directHint = new TextBlock();
            directHint.Text = "По одному домену в строке или через запятую (например: mybank.ru, rutracker.org)";
            directHint.Foreground = MainWindow.BrushFromHex("#8E9299");
            directHint.FontSize = 10.6;
            directHint.TextWrapping = TextWrapping.Wrap;
            directHint.Margin = new Thickness(0, 0, 0, 10);
            stack.Children.Add(directHint);

            TextBlock proxyLbl = new TextBlock();
            proxyLbl.Text = "Всегда через VPN (исключения из \u00abСайты РФ напрямую\u00bb)";
            proxyLbl.Foreground = MainWindow.BrushFromHex("#DEDAD2");
            proxyLbl.FontSize = 11.8;
            proxyLbl.FontWeight = FontWeights.Medium;
            proxyLbl.Margin = new Thickness(0, 2, 0, 0);
            stack.Children.Add(proxyLbl);

            _proxyBox = CreateMultilineDarkTextBox();
            _proxyBox.Text = (currentProxy != null && currentProxy.Count > 0) ? string.Join("\r\n", currentProxy.ToArray()) : "";
            _proxyBox.TextChanged += delegate { RefreshPresetVisuals(); };
            stack.Children.Add(_proxyBox);

            TextBlock proxyHint = new TextBlock();
            proxyHint.Text = "Например: kinopoisk.ru, habr.com \u2014 пойдут через VPN даже при обходе РФ";
            proxyHint.Foreground = MainWindow.BrushFromHex("#8E9299");
            proxyHint.FontSize = 10.6;
            proxyHint.TextWrapping = TextWrapping.Wrap;
            proxyHint.Margin = new Thickness(0, 0, 0, 12);
            stack.Children.Add(proxyHint);

            RefreshPresetVisuals();

            Grid btnGrid = new Grid();
            btnGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            btnGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(8) });
            btnGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });

            WpfButton cancelBtn = new WpfButton();
            cancelBtn.Template = flatBtnTemplate;
            cancelBtn.Content = new TextBlock { Text = "Отмена", Foreground = MainWindow.BrushFromHex("#DEDAD2"), FontSize = 12.2 };
            cancelBtn.Background = MainWindow.BrushFromHex("#202327");
            cancelBtn.BorderBrush = MainWindow.BrushFromHex("#2E333B");
            cancelBtn.BorderThickness = new Thickness(1);
            cancelBtn.Padding = new Thickness(10, 8, 10, 8);
            cancelBtn.Cursor = System.Windows.Input.Cursors.Hand;
            cancelBtn.Click += delegate { this.DialogResult = false; };
            Grid.SetColumn(cancelBtn, 0);

            WpfButton saveBtn = new WpfButton();
            saveBtn.Template = flatBtnTemplate;
            saveBtn.Content = new TextBlock { Text = "Сохранить", Foreground = MainWindow.BrushFromHex("#A8C4B2"), FontSize = 12.2, FontWeight = FontWeights.SemiBold };
            saveBtn.Background = MainWindow.BrushFromHex("#202B25");
            saveBtn.BorderBrush = MainWindow.BrushFromHex("#3B5244");
            saveBtn.BorderThickness = new Thickness(1);
            saveBtn.Padding = new Thickness(10, 8, 10, 8);
            saveBtn.Cursor = System.Windows.Input.Cursors.Hand;
            saveBtn.Click += delegate
            {
                ResultDirectText = _directBox.Text ?? "";
                ResultProxyText = _proxyBox.Text ?? "";
                this.DialogResult = true;
            };
            Grid.SetColumn(saveBtn, 2);

            btnGrid.Children.Add(cancelBtn);
            btnGrid.Children.Add(saveBtn);
            stack.Children.Add(btnGrid);

            outer.Child = card;
            this.Content = outer;
        }

        private static WpfButton CreateTargetPillButton(string text, ControlTemplate flatBtnTemplate)
        {
            WpfButton btn = new WpfButton();
            btn.Template = flatBtnTemplate;
            btn.Content = new TextBlock { Text = text, Foreground = MainWindow.BrushFromHex("#DEDAD2"), FontSize = 10.4, FontWeight = FontWeights.Medium };
            btn.Background = MainWindow.BrushFromHex("#202327");
            btn.BorderBrush = MainWindow.BrushFromHex("#2E333B");
            btn.BorderThickness = new Thickness(1);
            btn.Padding = new Thickness(8, 3, 8, 3);
            btn.Cursor = System.Windows.Input.Cursors.Hand;
            return btn;
        }

        private static List<string> ParseDomainTokens(string raw)
        {
            List<string> res = new List<string>();
            if (string.IsNullOrWhiteSpace(raw)) return res;
            HashSet<string> seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
            string[] parts = raw.Split(new char[] { ',', ';', '\r', '\n', ' ', '\t' }, StringSplitOptions.RemoveEmptyEntries);
            foreach (string p in parts)
            {
                string d = p.Trim().ToLowerInvariant();
                if (!string.IsNullOrEmpty(d) && seen.Add(d)) res.Add(d);
            }
            return res;
        }

        private void TogglePresetDomains(string domCsv)
        {
            WpfTextBox box = _targetProxy ? _proxyBox : _directBox;
            List<string> current = ParseDomainTokens(box.Text);
            List<string> preset = ParseDomainTokens(domCsv);
            if (preset.Count == 0) return;

            HashSet<string> curSet = new HashSet<string>(current, StringComparer.OrdinalIgnoreCase);
            bool allPresent = true;
            foreach (string d in preset)
            {
                if (!curSet.Contains(d)) { allPresent = false; break; }
            }

            if (allPresent)
            {
                HashSet<string> remSet = new HashSet<string>(preset, StringComparer.OrdinalIgnoreCase);
                List<string> kept = new List<string>();
                foreach (string d in current)
                {
                    if (!remSet.Contains(d)) kept.Add(d);
                }
                box.Text = string.Join("\r\n", kept.ToArray());
            }
            else
            {
                foreach (string d in preset)
                {
                    if (curSet.Add(d)) current.Add(d);
                }
                box.Text = string.Join("\r\n", current.ToArray());
            }
            RefreshPresetVisuals();
        }

        private void RefreshPresetVisuals()
        {
            if (_targetProxyBtn != null)
            {
                _targetProxyBtn.Background = MainWindow.BrushFromHex(_targetProxy ? "#202B25" : "#202327");
                _targetProxyBtn.BorderBrush = MainWindow.BrushFromHex(_targetProxy ? "#3B5244" : "#2E333B");
                TextBlock tb = _targetProxyBtn.Content as TextBlock;
                if (tb != null) tb.Foreground = MainWindow.BrushFromHex(_targetProxy ? "#A8C4B2" : "#8E9299");
            }
            if (_targetDirectBtn != null)
            {
                _targetDirectBtn.Background = MainWindow.BrushFromHex(!_targetProxy ? "#26231C" : "#202327");
                _targetDirectBtn.BorderBrush = MainWindow.BrushFromHex(!_targetProxy ? "#544632" : "#2E333B");
                TextBlock tb = _targetDirectBtn.Content as TextBlock;
                if (tb != null) tb.Foreground = MainWindow.BrushFromHex(!_targetProxy ? "#D8C3A0" : "#8E9299");
            }

            WpfTextBox activeBox = _targetProxy ? _proxyBox : _directBox;
            HashSet<string> activeSet = new HashSet<string>(ParseDomainTokens(activeBox != null ? activeBox.Text : ""), StringComparer.OrdinalIgnoreCase);
            foreach (KeyValuePair<WpfButton, string> kv in _presetChips)
            {
                List<string> pList = ParseDomainTokens(kv.Value);
                bool allIn = pList.Count > 0;
                foreach (string d in pList)
                {
                    if (!activeSet.Contains(d)) { allIn = false; break; }
                }
                kv.Key.Background = MainWindow.BrushFromHex(allIn ? (_targetProxy ? "#202B25" : "#26231C") : "#202327");
                kv.Key.BorderBrush = MainWindow.BrushFromHex(allIn ? (_targetProxy ? "#3B5244" : "#544632") : "#2E333B");
                TextBlock ctb = kv.Key.Content as TextBlock;
                if (ctb != null) ctb.Foreground = MainWindow.BrushFromHex(allIn ? (_targetProxy ? "#A8C4B2" : "#D8C3A0") : "#DEDAD2");
            }
        }

        private static WpfTextBox CreateMultilineDarkTextBox()
        {
            WpfTextBox tb = new WpfTextBox();
            tb.Background = MainWindow.BrushFromHex("#141619");
            tb.Foreground = MainWindow.BrushFromHex("#DEDAD2");
            tb.CaretBrush = MainWindow.BrushFromHex("#7C9E89");
            tb.BorderBrush = MainWindow.BrushFromHex("#2E333B");
            tb.BorderThickness = new Thickness(1);
            tb.Padding = new Thickness(8, 6, 8, 6);
            tb.FontSize = 11.8;
            tb.Height = 80;
            tb.AcceptsReturn = true;
            tb.TextWrapping = TextWrapping.Wrap;
            tb.VerticalScrollBarVisibility = ScrollBarVisibility.Auto;
            tb.Margin = new Thickness(0, 4, 0, 4);
            return tb;
        }

        private void ToggleDomainCapture()
        {
            if (_capturing)
            {
                StopDomainCapture(true);
                return;
            }
            if (_callDaemonRaw == null) return;
            _capturing = true;
            _capturePollInFlight = false;
            if (_captureContainer != null) _captureContainer.Visibility = Visibility.Visible;
            if (_captureBtn != null)
            {
                _captureBtn.Background = MainWindow.BrushFromHex("#29231B");
                _captureBtn.BorderBrush = MainWindow.BrushFromHex("#C2A679");
                TextBlock tb = _captureBtn.Content as TextBlock;
                if (tb != null)
                {
                    tb.Text = "\u23F9 Стоп (30 с)";
                    tb.Foreground = MainWindow.BrushFromHex("#D8C3A0");
                }
            }
            RenderCapturedPlaceholder("Захват запущен — откройте сайт или программу...");

            Task.Factory.StartNew(delegate()
            {
                try { _callDaemonRaw("POST", "/domains/capture/start", "{}", 4000); } catch { }
            });

            if (_captureTimer == null)
            {
                _captureTimer = new DispatcherTimer();
                _captureTimer.Interval = TimeSpan.FromMilliseconds(1200);
                _captureTimer.Tick += delegate { PollCapturedDomainsOnce(); };
            }
            _captureTimer.Start();
        }

        private void StopDomainCapture(bool notifyDaemon)
        {
            bool wasCapturing = _capturing;
            _capturing = false;
            if (_captureTimer != null) _captureTimer.Stop();
            if (_captureBtn != null)
            {
                _captureBtn.Background = MainWindow.BrushFromHex("#202327");
                _captureBtn.BorderBrush = MainWindow.BrushFromHex("#3B5244");
                TextBlock tb = _captureBtn.Content as TextBlock;
                if (tb != null)
                {
                    tb.Text = "\u25B6 Захват 30 с";
                    tb.Foreground = MainWindow.BrushFromHex("#A8C4B2");
                }
            }
            if (notifyDaemon && wasCapturing && _callDaemonRaw != null)
            {
                Task.Factory.StartNew(delegate()
                {
                    try { _callDaemonRaw("POST", "/domains/capture/stop", "{}", 2500); } catch { }
                });
            }
        }

        private void RenderCapturedPlaceholder(string text)
        {
            if (_captureListPanel == null) return;
            _captureListPanel.Children.Clear();
            TextBlock ph = new TextBlock();
            ph.Text = text;
            ph.Foreground = MainWindow.BrushFromHex("#8E9299");
            ph.FontSize = 10.6;
            ph.Padding = new Thickness(4, 4, 4, 4);
            _captureListPanel.Children.Add(ph);
        }

        private void PollCapturedDomainsOnce()
        {
            if (!_capturing || _dialogClosed || _capturePollInFlight || _callDaemonRaw == null) return;
            _capturePollInFlight = true;
            Task.Factory.StartNew(delegate()
            {
                try { return _callDaemonRaw("GET", "/domains/capture", null, 3000); }
                catch { return ""; }
            }).ContinueWith(delegate(Task<string> t)
            {
                this.Dispatcher.BeginInvoke(new Action(delegate()
                {
                    _capturePollInFlight = false;
                    if (_dialogClosed || !_capturing) return;
                    string raw = (t.Exception == null) ? t.Result : "";
                    if (string.IsNullOrEmpty(raw)) return;
                    try
                    {
                        JavaScriptSerializer ser = new JavaScriptSerializer();
                        Dictionary<string, object> root = ser.Deserialize<Dictionary<string, object>>(raw);
                        if (root == null) return;
                        bool active = root.ContainsKey("active") && Convert.ToBoolean(root["active"]);
                        int remSec = root.ContainsKey("remaining_sec") ? Convert.ToInt32(root["remaining_sec"]) : 0;
                        if (_captureBtn != null && active)
                        {
                            TextBlock tb = _captureBtn.Content as TextBlock;
                            if (tb != null) tb.Text = "\u23F9 Стоп (" + remSec + " с)";
                        }
                        if (_captureListPanel != null && root.ContainsKey("items") && root["items"] is IEnumerable)
                        {
                            List<Dictionary<string, object>> rows = new List<Dictionary<string, object>>();
                            foreach (object obj in (IEnumerable)root["items"])
                            {
                                Dictionary<string, object> d = obj as Dictionary<string, object>;
                                if (d != null && d.ContainsKey("domain")) rows.Add(d);
                            }
                            if (rows.Count == 0)
                            {
                                RenderCapturedPlaceholder(active ? "Слушаем обращения доменов..." : "Захват завершён — новых доменов нет");
                            }
                            else
                            {
                                _captureListPanel.Children.Clear();
                                foreach (Dictionary<string, object> row in rows)
                                {
                                    string dom = Convert.ToString(row["domain"]) ?? "";
                                    string rt = row.ContainsKey("route") ? (Convert.ToString(row["route"]) ?? "proxy") : "proxy";
                                    if (!string.IsNullOrEmpty(dom))
                                    {
                                        _captureListPanel.Children.Add(BuildCapturedDomainRow(dom, rt));
                                    }
                                }
                            }
                        }
                        if (!active) StopDomainCapture(false);
                    }
                    catch { }
                }));
            });
        }

        private UIElement BuildCapturedDomainRow(string dom, string route)
        {
            Grid g = new Grid();
            g.Margin = new Thickness(0, 2, 0, 2);
            g.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            g.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            g.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

            TextBlock dTb = new TextBlock();
            dTb.Text = dom;
            dTb.Foreground = MainWindow.BrushFromHex("#DEDAD2");
            dTb.FontSize = 11.0;
            dTb.VerticalAlignment = VerticalAlignment.Center;
            dTb.TextTrimming = TextTrimming.CharacterEllipsis;
            dTb.ToolTip = dom;
            Grid.SetColumn(dTb, 0);

            bool isProxy = string.Equals(route, "proxy", StringComparison.OrdinalIgnoreCase);
            Border badge = new Border();
            badge.CornerRadius = new CornerRadius(5);
            badge.Padding = new Thickness(5, 1, 5, 1);
            badge.Margin = new Thickness(6, 0, 6, 0);
            badge.VerticalAlignment = VerticalAlignment.Center;
            badge.Background = MainWindow.BrushFromHex(isProxy ? "#202B25" : "#26231C");
            TextBlock bTb = new TextBlock();
            bTb.Text = isProxy ? "VPN" : "Прямо";
            bTb.Foreground = MainWindow.BrushFromHex(isProxy ? "#A8C4B2" : "#D8C3A0");
            bTb.FontSize = 9.5;
            bTb.FontWeight = FontWeights.SemiBold;
            badge.Child = bTb;
            Grid.SetColumn(badge, 1);

            StackPanel btns = new StackPanel();
            btns.Orientation = WpfOrientation.Horizontal;
            WpfButton addVpnBtn = CreateCaptureActionPill("+ VPN", "#202B25", "#3B5244", "#A8C4B2");
            addVpnBtn.Margin = new Thickness(0, 0, 4, 0);
            string capturedDom = dom;
            addVpnBtn.Click += delegate { AddCapturedDomain(capturedDom, true, addVpnBtn); };

            WpfButton addDirBtn = CreateCaptureActionPill("+ Прямо", "#26231C", "#544632", "#D8C3A0");
            addDirBtn.Click += delegate { AddCapturedDomain(capturedDom, false, addDirBtn); };

            btns.Children.Add(addVpnBtn);
            btns.Children.Add(addDirBtn);
            Grid.SetColumn(btns, 2);

            g.Children.Add(dTb);
            g.Children.Add(badge);
            g.Children.Add(btns);
            return g;
        }

        private WpfButton CreateCaptureActionPill(string label, string bgHex, string bdHex, string fgHex)
        {
            WpfButton b = new WpfButton();
            if (_flatBtnTemplate != null) b.Template = _flatBtnTemplate;
            b.Content = new TextBlock { Text = label, Foreground = MainWindow.BrushFromHex(fgHex), FontSize = 9.8, FontWeight = FontWeights.SemiBold };
            b.Background = MainWindow.BrushFromHex(bgHex);
            b.BorderBrush = MainWindow.BrushFromHex(bdHex);
            b.BorderThickness = new Thickness(1);
            b.Padding = new Thickness(6, 2, 6, 2);
            b.Cursor = System.Windows.Input.Cursors.Hand;
            return b;
        }

        private void AddCapturedDomain(string dom, bool toProxy, WpfButton pill)
        {
            WpfTextBox targetBox = toProxy ? _proxyBox : _directBox;
            WpfTextBox otherBox = toProxy ? _directBox : _proxyBox;
            if (targetBox != null)
            {
                List<string> cur = ParseDomainTokens(targetBox.Text);
                HashSet<string> set = new HashSet<string>(cur, StringComparer.OrdinalIgnoreCase);
                if (set.Add(dom)) cur.Add(dom);
                targetBox.Text = string.Join("\r\n", cur.ToArray());
            }
            if (otherBox != null)
            {
                List<string> curOther = ParseDomainTokens(otherBox.Text);
                List<string> kept = new List<string>();
                foreach (string d in curOther)
                {
                    if (!string.Equals(d, dom, StringComparison.OrdinalIgnoreCase)) kept.Add(d);
                }
                if (kept.Count != curOther.Count) otherBox.Text = string.Join("\r\n", kept.ToArray());
            }
            RefreshPresetVisuals();
            if (pill != null)
            {
                TextBlock tb = pill.Content as TextBlock;
                if (tb != null) tb.Text = "\u2713 " + (toProxy ? "VPN" : "Прямо");
            }
        }
    }

    public class LeakCheckDialog : Window
    {
        private Func<string, string, string, int, string> _callDaemonRaw;
        private TextBlock _valVpnIp;
        private TextBlock _valDirectIp;
        private TextBlock _valDoh;
        private TextBlock _valIpv6;
        private TextBlock _valGeo;
        private TextBlock _statusNote;
        private WpfButton _geoUpdateBtn;
        private WpfButton _retryBtn;
        private DispatcherTimer _geoPollTimer;
        private int _geoPollTicks;
        private volatile bool _busy;
        private volatile bool _closed;

        public LeakCheckDialog(Window owner, ControlTemplate flatBtnTemplate, Func<string, string, string, int, string> callDaemonRaw)
        {
            _callDaemonRaw = callDaemonRaw;
            this.Owner = owner;
            this.Title = "Проверка IP, утечек и баз РФ";
            this.Width = 448;
            this.SizeToContent = SizeToContent.Height;
            this.ResizeMode = ResizeMode.NoResize;
            this.WindowStyle = WindowStyle.None;
            this.AllowsTransparency = true;
            this.Background = WpfBrushes.Transparent;
            this.WindowStartupLocation = WindowStartupLocation.CenterOwner;
            this.FontFamily = new System.Windows.Media.FontFamily("Segoe UI");

            Border outer = new Border();
            outer.Padding = new Thickness(4);
            outer.Background = WpfBrushes.Transparent;

            StackPanel dialogHost;
            Border card = MainWindow.CreateNordicDialogCard(out dialogHost);
            StackPanel stack = new StackPanel();
            stack.Margin = new Thickness(18, 14, 18, 16);
            dialogHost.Children.Add(stack);

            Grid hdr = new Grid();
            hdr.Background = WpfBrushes.Transparent;
            hdr.MouseLeftButtonDown += delegate(object sender, MouseButtonEventArgs e)
            {
                if (e.ChangedButton == MouseButton.Left) this.DragMove();
            };
            hdr.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            hdr.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

            TextBlock title = new TextBlock();
            title.Text = "Проверка IP, утечек и баз РФ";
            title.Foreground = MainWindow.BrushFromHex("#DEDAD2");
            title.FontSize = 15;
            title.FontWeight = FontWeights.SemiBold;
            title.VerticalAlignment = VerticalAlignment.Center;
            Grid.SetColumn(title, 0);

            WpfButton xBtn = MainWindow.CreateDialogCloseButton();
            xBtn.Click += delegate { this.Close(); };
            Grid.SetColumn(xBtn, 1);
            hdr.Children.Add(title);
            hdr.Children.Add(xBtn);
            stack.Children.Add(hdr);

            Border box = new Border();
            box.Background = MainWindow.BrushFromHex("#202327");
            box.BorderBrush = MainWindow.BrushFromHex("#282B30");
            box.BorderThickness = new Thickness(1);
            box.CornerRadius = new CornerRadius(10);
            box.Padding = new Thickness(12, 8, 12, 8);
            box.Margin = new Thickness(0, 12, 0, 10);

            StackPanel rows = new StackPanel();
            _valVpnIp = AddCheckRow(rows, "Внешний IP (через VPN)", "Проверяем...", true);
            _valDirectIp = AddCheckRow(rows, "Прямой IP (обход РФ)", "Проверяем...", true);
            _valDoh = AddCheckRow(rows, "Защита DNS (DoH)", "Проверяем...", true);
            _valIpv6 = AddCheckRow(rows, "Утечка IPv6", "Проверяем...", true);
            _valGeo = AddCheckRow(rows, "Базы РФ (geosite / geoip)", "Проверяем...", false);
            box.Child = rows;
            stack.Children.Add(box);

            _statusNote = new TextBlock();
            _statusNote.Text = "Выполняется живая проверка сплит-туннеля и утечек...";
            _statusNote.Foreground = MainWindow.BrushFromHex("#8E9299");
            _statusNote.FontSize = 11.0;
            _statusNote.TextWrapping = TextWrapping.Wrap;
            _statusNote.Margin = new Thickness(0, 0, 0, 12);
            stack.Children.Add(_statusNote);

            Grid btnGrid = new Grid();
            btnGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1.2, GridUnitType.Star) });
            btnGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(7) });
            btnGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(0.9, GridUnitType.Star) });
            btnGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(7) });
            btnGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(0.9, GridUnitType.Star) });

            _geoUpdateBtn = CreateActionBtn("Обновить базы РФ", "#202B25", "#3B5244", "#A8C4B2", flatBtnTemplate);
            _geoUpdateBtn.Click += delegate { TriggerGeodataUpdate(); };
            Grid.SetColumn(_geoUpdateBtn, 0);

            _retryBtn = CreateActionBtn("Повторить", "#202327", "#2E333B", "#DEDAD2", flatBtnTemplate);
            _retryBtn.Click += delegate { RunLeakCheckAsync(); };
            Grid.SetColumn(_retryBtn, 2);

            WpfButton closeBtn = CreateActionBtn("Закрыть", "#202327", "#2E333B", "#DEDAD2", flatBtnTemplate);
            closeBtn.Click += delegate { this.Close(); };
            Grid.SetColumn(closeBtn, 4);

            btnGrid.Children.Add(_geoUpdateBtn);
            btnGrid.Children.Add(_retryBtn);
            btnGrid.Children.Add(closeBtn);
            stack.Children.Add(btnGrid);

            outer.Child = card;
            this.Content = outer;

            this.Closed += delegate
            {
                _closed = true;
                if (_geoPollTimer != null) _geoPollTimer.Stop();
            };
            this.Loaded += delegate { RunLeakCheckAsync(); };
        }

        private static TextBlock AddCheckRow(StackPanel parent, string label, string initVal, bool divider)
        {
            Grid g = new Grid();
            g.Margin = new Thickness(0, 5, 0, 5);
            g.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(165) });
            g.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });

            TextBlock k = new TextBlock();
            k.Text = label;
            k.Foreground = MainWindow.BrushFromHex("#8E9299");
            k.FontSize = 11.2;
            k.VerticalAlignment = VerticalAlignment.Center;
            Grid.SetColumn(k, 0);

            TextBlock v = new TextBlock();
            v.Text = initVal;
            v.Foreground = MainWindow.BrushFromHex("#DEDAD2");
            v.FontSize = 11.2;
            v.FontWeight = FontWeights.SemiBold;
            v.HorizontalAlignment = WpfHorizontalAlignment.Right;
            v.TextAlignment = TextAlignment.Right;
            v.TextWrapping = TextWrapping.Wrap;
            v.VerticalAlignment = VerticalAlignment.Center;
            Grid.SetColumn(v, 1);

            g.Children.Add(k);
            g.Children.Add(v);
            parent.Children.Add(g);

            if (divider)
            {
                Border d = new Border();
                d.Height = 1;
                d.Background = MainWindow.BrushFromHex("#282B30");
                parent.Children.Add(d);
            }
            return v;
        }

        private static WpfButton CreateActionBtn(string text, string bgHex, string bdHex, string fgHex, ControlTemplate flatBtnTemplate)
        {
            WpfButton btn = new WpfButton();
            btn.Template = flatBtnTemplate;
            btn.Content = new TextBlock { Text = text, Foreground = MainWindow.BrushFromHex(fgHex), FontSize = 11.4, FontWeight = FontWeights.SemiBold };
            btn.Background = MainWindow.BrushFromHex(bgHex);
            btn.BorderBrush = MainWindow.BrushFromHex(bdHex);
            btn.BorderThickness = new Thickness(1);
            btn.Padding = new Thickness(8, 7, 8, 7);
            btn.Cursor = System.Windows.Input.Cursors.Hand;
            return btn;
        }

        private void RunLeakCheckAsync()
        {
            if (_busy || _closed || _callDaemonRaw == null) return;
            _busy = true;
            _retryBtn.IsEnabled = false;
            _statusNote.Text = "Проверяем VPN IP, прямой IP, DoH, IPv6 и даты баз РФ...";
            _statusNote.Foreground = MainWindow.BrushFromHex("#C2A679");

            Task.Factory.StartNew(delegate()
            {
                try { return _callDaemonRaw("POST", "/diag/leaks", "{}", 15000); }
                catch { return ""; }
            }).ContinueWith(delegate(Task<string> t)
            {
                this.Dispatcher.BeginInvoke(new Action(delegate()
                {
                    _busy = false;
                    if (_closed) return;
                    _retryBtn.IsEnabled = true;
                    string raw = (t.Exception == null) ? t.Result : "";
                    if (string.IsNullOrEmpty(raw))
                    {
                        _statusNote.Text = "Служба не ответила на запрос проверки.";
                        _statusNote.Foreground = MainWindow.BrushFromHex("#D4A19C");
                        return;
                    }
                    try
                    {
                        JavaScriptSerializer ser = new JavaScriptSerializer();
                        Dictionary<string, object> d = ser.Deserialize<Dictionary<string, object>>(raw);
                        if (d == null) return;

                        bool vpnOn = d.ContainsKey("vpn_enabled") && Convert.ToBoolean(d["vpn_enabled"]);
                        bool fullVpn = d.ContainsKey("full_vpn") && Convert.ToBoolean(d["full_vpn"]);
                        string vpnIp = d.ContainsKey("vpn_ip") ? (Convert.ToString(d["vpn_ip"]) ?? "") : "";
                        string vpnLoc = d.ContainsKey("vpn_loc") ? (Convert.ToString(d["vpn_loc"]) ?? "") : "";
                        string dirIp = d.ContainsKey("direct_ip") ? (Convert.ToString(d["direct_ip"]) ?? "") : "";
                        bool splitOk = d.ContainsKey("split_ok") && Convert.ToBoolean(d["split_ok"]);
                        bool dohOk = d.ContainsKey("doh_ok") && Convert.ToBoolean(d["doh_ok"]);
                        string v6State = d.ContainsKey("ipv6_state") ? (Convert.ToString(d["ipv6_state"]) ?? "ok") : "ok";
                        string v6Note = d.ContainsKey("ipv6_note") ? (Convert.ToString(d["ipv6_note"]) ?? "") : "";
                        string gsDate = d.ContainsKey("geosite_date") ? (Convert.ToString(d["geosite_date"]) ?? "нет") : "нет";
                        string giDate = d.ContainsKey("geoip_date") ? (Convert.ToString(d["geoip_date"]) ?? "нет") : "нет";
                        bool geoUpd = d.ContainsKey("geodata_updating") && Convert.ToBoolean(d["geodata_updating"]);
                        string geoRes = d.ContainsKey("geodata_result") ? (Convert.ToString(d["geodata_result"]) ?? "") : "";

                        if (!vpnOn)
                        {
                            _valVpnIp.Text = "VPN выключен";
                            _valVpnIp.Foreground = MainWindow.BrushFromHex("#8E9299");
                        }
                        else if (!string.IsNullOrEmpty(vpnIp))
                        {
                            _valVpnIp.Text = string.IsNullOrEmpty(vpnLoc) ? vpnIp : (vpnIp + " (" + vpnLoc + ")");
                            _valVpnIp.Foreground = MainWindow.BrushFromHex("#A8C4B2");
                        }
                        else
                        {
                            _valVpnIp.Text = "Не определился";
                            _valVpnIp.Foreground = MainWindow.BrushFromHex("#C2A679");
                        }

                        if (vpnOn && fullVpn)
                        {
                            _valDirectIp.Text = "Full VPN: весь трафик через VPN";
                            _valDirectIp.Foreground = MainWindow.BrushFromHex("#A8C4B2");
                        }
                        else if (!string.IsNullOrEmpty(dirIp))
                        {
                            _valDirectIp.Text = splitOk ? (dirIp + " (сплит ОК)") : dirIp;
                            _valDirectIp.Foreground = MainWindow.BrushFromHex(splitOk ? "#A8C4B2" : "#C2A679");
                        }
                        else
                        {
                            _valDirectIp.Text = "Не определился";
                            _valDirectIp.Foreground = MainWindow.BrushFromHex("#8E9299");
                        }

                        _valDoh.Text = dohOk ? "Активна (Xray + TUN DoH)" : (vpnOn ? "Отключена" : "Только при включённом VPN");
                        _valDoh.Foreground = MainWindow.BrushFromHex(dohOk ? "#A8C4B2" : (vpnOn ? "#D4A19C" : "#8E9299"));

                        _valIpv6.Text = string.IsNullOrEmpty(v6Note) ? "OK" : v6Note;
                        _valIpv6.Foreground = MainWindow.BrushFromHex(v6State == "warn" ? "#C2A679" : "#A8C4B2");

                        string geoText = gsDate + " / " + giDate;
                        if (geoUpd) geoText += " (обновляется...)";
                        else if (geoRes == "up_to_date") geoText += " (свежие)";
                        else if (geoRes.StartsWith("updated:")) geoText += " (обновлены)";
                        _valGeo.Text = geoText;
                        _valGeo.Foreground = MainWindow.BrushFromHex(geoUpd ? "#C2A679" : "#DEDAD2");

                        bool routeOk = fullVpn ? (!string.IsNullOrEmpty(vpnIp)) : splitOk;
                        if (vpnOn && routeOk && dohOk && v6State != "warn")
                        {
                            _statusNote.Text = fullVpn
                                ? ("Полный VPN работает чисто: весь трафик выходит через " + vpnIp + " без утечки DNS/IPv6.")
                                : ("Сплит-туннель работает чисто: зарубежный трафик выходит через " + vpnIp + ", сайты РФ идут напрямую без утечки DNS/IPv6.");
                            _statusNote.Foreground = MainWindow.BrushFromHex("#A8C4B2");
                        }
                        else if (!vpnOn)
                        {
                            _statusNote.Text = "Включите VPN, чтобы проверить выходной IP туннеля и DoH.";
                            _statusNote.Foreground = MainWindow.BrushFromHex("#8E9299");
                        }
                        else
                        {
                            _statusNote.Text = "Проверка завершена — обратите внимание на выделенные пункты выше.";
                            _statusNote.Foreground = MainWindow.BrushFromHex("#C2A679");
                        }

                        if (!geoUpd && _geoPollTimer != null) _geoPollTimer.Stop();
                    }
                    catch { }
                }));
            });
        }

        private void TriggerGeodataUpdate()
        {
            if (_closed || _callDaemonRaw == null) return;
            _geoUpdateBtn.IsEnabled = false;
            _statusNote.Text = "Загружаем свежие базы geosite.dat и geoip.dat через VPN...";
            _statusNote.Foreground = MainWindow.BrushFromHex("#C2A679");

            Task.Factory.StartNew(delegate()
            {
                try { return _callDaemonRaw("POST", "/geodata/update", "{}", 6000); }
                catch { return ""; }
            }).ContinueWith(delegate(Task<string> t)
            {
                this.Dispatcher.BeginInvoke(new Action(delegate()
                {
                    if (_closed) return;
                    _geoUpdateBtn.IsEnabled = true;
                    string raw = (t.Exception == null) ? t.Result : "";
                    if (string.IsNullOrEmpty(raw))
                    {
                        _statusNote.Text = "Не удалось запустить обновление баз РФ (служба не ответила).";
                        _statusNote.Foreground = MainWindow.BrushFromHex("#D4A19C");
                        return;
                    }
                    try
                    {
                        JavaScriptSerializer ser = new JavaScriptSerializer();
                        Dictionary<string, object> d = ser.Deserialize<Dictionary<string, object>>(raw);
                        if (d == null)
                        {
                            _statusNote.Text = "Некорректный ответ службы при обновлении баз РФ.";
                            _statusNote.Foreground = MainWindow.BrushFromHex("#D4A19C");
                            return;
                        }
                        if (d.ContainsKey("message"))
                        {
                            _statusNote.Text = Convert.ToString(d["message"]) ?? "Запрос отправлен";
                        }
                        bool running = d.ContainsKey("running") && Convert.ToBoolean(d["running"]);
                        if (running)
                        {
                            _geoPollTicks = 0;
                            if (_geoPollTimer == null)
                            {
                                _geoPollTimer = new DispatcherTimer();
                                _geoPollTimer.Interval = TimeSpan.FromMilliseconds(3500);
                                _geoPollTimer.Tick += delegate
                                {
                                    _geoPollTicks++;
                                    RunLeakCheckAsync();
                                    if (_geoPollTicks >= 6 && _geoPollTimer != null) _geoPollTimer.Stop();
                                };
                            }
                            _geoPollTimer.Start();
                        }
                    }
                    catch
                    {
                        _statusNote.Text = "Ошибка обработки ответа службы при обновлении баз РФ.";
                        _statusNote.Foreground = MainWindow.BrushFromHex("#D4A19C");
                    }
                }));
            });
        }
    }

    public class AppDiagResult
    {
        public bool Ok;
        public string Status = "idle";
        public string AppName = "";
        public string Mode = "";
        public int Port;
        public int Pids;
        public int ViaProxy;
        public int ViaTun;
        public int Direct;
        public int Udp;
        public string Summary = "";
        public string Hint = "";
        public List<string> SampleDirect;

        public AppDiagResult()
        {
            SampleDirect = new List<string>();
        }
    }

    public class AppDiagDialog : Window
    {
        private Border _statusBadge;
        private TextBlock _statusBadgeText;
        private TextBlock _tilePidsVal;
        private TextBlock _tileProxyVal;
        private TextBlock _tileTunVal;
        private TextBlock _tileDirectVal;
        private TextBlock _summaryText;
        private TextBlock _hintText;
        private TextBlock _samplesLbl;
        private TextBlock _samplesText;
        private WpfButton _fixBtn;
        private WpfButton _refreshBtn;
        private Func<AppDiagResult> _onRefresh;
        private Func<AppDiagResult> _onAutoFix;
        private volatile bool _closed;

        public AppDiagDialog(Window owner, AppDiagResult initial, ControlTemplate flatBtnTemplate, Func<AppDiagResult> onRefresh, Func<AppDiagResult> onAutoFix)
        {
            _onRefresh = onRefresh;
            _onAutoFix = onAutoFix;
            this.Closed += delegate { _closed = true; };
            this.Owner = owner;
            this.Title = "Диагностика приложения";
            this.Width = 416;
            this.SizeToContent = SizeToContent.Height;
            this.ResizeMode = ResizeMode.NoResize;
            this.ShowInTaskbar = false;
            this.WindowStyle = WindowStyle.None;
            this.AllowsTransparency = true;
            this.Background = WpfBrushes.Transparent;
            this.WindowStartupLocation = WindowStartupLocation.CenterOwner;
            this.FontFamily = new System.Windows.Media.FontFamily("Segoe UI");

            Border outer = new Border();
            outer.Padding = new Thickness(4);
            outer.Background = WpfBrushes.Transparent;

            StackPanel dialogHost;
            Border card = MainWindow.CreateNordicDialogCard(out dialogHost);
            StackPanel stack = new StackPanel();
            stack.Margin = new Thickness(18, 14, 18, 16);
            dialogHost.Children.Add(stack);

            Grid hdr = new Grid();
            hdr.Background = WpfBrushes.Transparent;
            hdr.MouseLeftButtonDown += delegate(object sender, MouseButtonEventArgs e)
            {
                if (e.ChangedButton == MouseButton.Left) this.DragMove();
            };
            hdr.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            hdr.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

            StackPanel titleCol = new StackPanel();
            titleCol.VerticalAlignment = VerticalAlignment.Center;
            TextBlock title = new TextBlock();
            title.Text = !string.IsNullOrEmpty(initial.AppName) ? ("Проверка: " + initial.AppName) : "Диагностика программы";
            title.Foreground = MainWindow.BrushFromHex("#DEDAD2");
            title.FontSize = 14.5;
            title.FontWeight = FontWeights.SemiBold;
            title.TextTrimming = TextTrimming.CharacterEllipsis;
            titleCol.Children.Add(title);

            string modeLabel = string.IsNullOrEmpty(initial.Mode) ? "прокси" : initial.Mode;
            if (initial.Port > 0) modeLabel += " • :" + initial.Port;
            TextBlock sub = new TextBlock();
            sub.Text = modeLabel;
            sub.Foreground = MainWindow.BrushFromHex("#8E9299");
            sub.FontSize = 10.6;
            sub.Margin = new Thickness(0, 1, 0, 0);
            titleCol.Children.Add(sub);
            Grid.SetColumn(titleCol, 0);

            WpfButton xBtn = MainWindow.CreateDialogCloseButton();
            xBtn.Click += delegate { this.Close(); };
            Grid.SetColumn(xBtn, 1);

            hdr.Children.Add(titleCol);
            hdr.Children.Add(xBtn);
            stack.Children.Add(hdr);

            _statusBadge = new Border();
            _statusBadge.CornerRadius = new CornerRadius(10);
            _statusBadge.BorderThickness = new Thickness(1);
            _statusBadge.Padding = new Thickness(10, 6, 10, 6);
            _statusBadge.Margin = new Thickness(0, 10, 0, 10);
            _statusBadgeText = new TextBlock();
            _statusBadgeText.FontSize = 12;
            _statusBadgeText.FontWeight = FontWeights.SemiBold;
            _statusBadgeText.TextWrapping = TextWrapping.Wrap;
            _statusBadge.Child = _statusBadgeText;
            stack.Children.Add(_statusBadge);

            // 4 compact metric tiles
            Grid tiles = new Grid();
            tiles.Margin = new Thickness(0, 0, 0, 10);
            for (int c = 0; c < 4; c++)
            {
                tiles.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
                if (c < 3) tiles.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(6) });
            }
            tiles.Children.Add(BuildTile("ПРОЦЕССЫ", out _tilePidsVal, 0));
            tiles.Children.Add(BuildTile("ПРОКСИ", out _tileProxyVal, 2));
            tiles.Children.Add(BuildTile("MINI-TUN", out _tileTunVal, 4));
            tiles.Children.Add(BuildTile("НАПРЯМУЮ", out _tileDirectVal, 6));
            stack.Children.Add(tiles);

            _summaryText = new TextBlock();
            _summaryText.Foreground = MainWindow.BrushFromHex("#DEDAD2");
            _summaryText.FontSize = 12;
            _summaryText.TextWrapping = TextWrapping.Wrap;
            _summaryText.Margin = new Thickness(0, 0, 0, 8);
            stack.Children.Add(_summaryText);

            Border hintBox = new Border();
            hintBox.Background = MainWindow.BrushFromHex("#202327");
            hintBox.BorderBrush = MainWindow.BrushFromHex("#282B30");
            hintBox.BorderThickness = new Thickness(1);
            hintBox.CornerRadius = new CornerRadius(10);
            hintBox.Padding = new Thickness(10, 8, 10, 8);
            hintBox.Margin = new Thickness(0, 0, 0, 10);
            _hintText = new TextBlock();
            _hintText.Foreground = MainWindow.BrushFromHex("#8E9299");
            _hintText.FontSize = 11.4;
            _hintText.TextWrapping = TextWrapping.Wrap;
            hintBox.Child = _hintText;
            stack.Children.Add(hintBox);

            _samplesLbl = new TextBlock();
            _samplesLbl.Text = "Примеры прямых подключений:";
            _samplesLbl.Foreground = MainWindow.BrushFromHex("#6E7278");
            _samplesLbl.FontSize = 10.6;
            _samplesLbl.Margin = new Thickness(0, 0, 0, 3);
            stack.Children.Add(_samplesLbl);

            _samplesText = new TextBlock();
            _samplesText.Foreground = MainWindow.BrushFromHex("#C2A679");
            _samplesText.FontSize = 11;
            _samplesText.TextWrapping = TextWrapping.Wrap;
            _samplesText.Margin = new Thickness(0, 0, 0, 10);
            stack.Children.Add(_samplesText);

            _fixBtn = new WpfButton();
            _fixBtn.Template = flatBtnTemplate;
            _fixBtn.Content = new TextBlock { Text = "Починить и перезапустить через VPN", Foreground = MainWindow.BrushFromHex("#A8C4B2"), FontSize = 12, FontWeight = FontWeights.SemiBold };
            _fixBtn.Background = MainWindow.BrushFromHex("#202B25");
            _fixBtn.BorderBrush = MainWindow.BrushFromHex("#3B5244");
            _fixBtn.BorderThickness = new Thickness(1);
            _fixBtn.Padding = new Thickness(10, 8, 10, 8);
            _fixBtn.Margin = new Thickness(0, 0, 0, 8);
            _fixBtn.Cursor = System.Windows.Input.Cursors.Hand;
            _fixBtn.Click += FixBtn_Click;
            stack.Children.Add(_fixBtn);

            Grid btnGrid = new Grid();
            btnGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            btnGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(8) });
            btnGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });

            _refreshBtn = new WpfButton();
            _refreshBtn.Template = flatBtnTemplate;
            _refreshBtn.Content = new TextBlock { Text = "\u21BB Повторить", Foreground = MainWindow.BrushFromHex("#DEDAD2"), FontSize = 12 };
            _refreshBtn.Background = MainWindow.BrushFromHex("#202327");
            _refreshBtn.BorderBrush = MainWindow.BrushFromHex("#2E333B");
            _refreshBtn.BorderThickness = new Thickness(1);
            _refreshBtn.Padding = new Thickness(10, 8, 10, 8);
            _refreshBtn.Cursor = System.Windows.Input.Cursors.Hand;
            _refreshBtn.Click += RefreshBtn_Click;
            Grid.SetColumn(_refreshBtn, 0);

            WpfButton closeBtn = new WpfButton();
            closeBtn.Template = flatBtnTemplate;
            closeBtn.Content = new TextBlock { Text = "Закрыть", Foreground = MainWindow.BrushFromHex("#DEDAD2"), FontSize = 12, FontWeight = FontWeights.SemiBold };
            closeBtn.Background = MainWindow.BrushFromHex("#202327");
            closeBtn.BorderBrush = MainWindow.BrushFromHex("#2E333B");
            closeBtn.BorderThickness = new Thickness(1);
            closeBtn.Padding = new Thickness(10, 8, 10, 8);
            closeBtn.Cursor = System.Windows.Input.Cursors.Hand;
            closeBtn.Click += delegate { this.Close(); };
            Grid.SetColumn(closeBtn, 2);

            btnGrid.Children.Add(_refreshBtn);
            btnGrid.Children.Add(closeBtn);
            stack.Children.Add(btnGrid);

            outer.Child = card;
            this.Content = outer;

            ApplyDiagResult(initial);
        }

        private static Border BuildTile(string label, out TextBlock valTb, int col)
        {
            Border b = new Border();
            b.Background = MainWindow.BrushFromHex("#202327");
            b.BorderBrush = MainWindow.BrushFromHex("#282B30");
            b.BorderThickness = new Thickness(1);
            b.CornerRadius = new CornerRadius(10);
            b.Padding = new Thickness(6, 6, 6, 6);

            StackPanel sp = new StackPanel();
            sp.HorizontalAlignment = WpfHorizontalAlignment.Center;
            TextBlock l = new TextBlock();
            l.Text = label;
            l.Foreground = MainWindow.BrushFromHex("#6E7278");
            l.FontSize = 9;
            l.FontWeight = FontWeights.SemiBold;
            l.HorizontalAlignment = WpfHorizontalAlignment.Center;

            valTb = new TextBlock();
            valTb.Text = "0";
            valTb.Foreground = MainWindow.BrushFromHex("#DEDAD2");
            valTb.FontSize = 14;
            valTb.FontWeight = FontWeights.SemiBold;
            valTb.HorizontalAlignment = WpfHorizontalAlignment.Center;
            valTb.Margin = new Thickness(0, 1, 0, 0);

            sp.Children.Add(l);
            sp.Children.Add(valTb);
            b.Child = sp;
            Grid.SetColumn(b, col);
            return b;
        }

        private void ApplyDiagResult(AppDiagResult r)
        {
            _tilePidsVal.Text = r.Pids.ToString();
            _tileProxyVal.Text = r.ViaProxy.ToString();
            _tileProxyVal.Foreground = (r.ViaProxy > 0) ? MainWindow.BrushFromHex("#A8C4B2") : MainWindow.BrushFromHex("#8E9299");
            _tileTunVal.Text = r.ViaTun.ToString();
            _tileTunVal.Foreground = (r.ViaTun > 0) ? MainWindow.BrushFromHex("#A8C4B2") : MainWindow.BrushFromHex("#8E9299");
            _tileDirectVal.Text = r.Direct.ToString();
            _tileDirectVal.Foreground = (r.Direct > 0) ? MainWindow.BrushFromHex("#C2A679") : MainWindow.BrushFromHex("#8E9299");

            if (!r.Ok)
            {
                _statusBadge.Background = MainWindow.BrushFromHex("#281D1D");
                _statusBadge.BorderBrush = MainWindow.BrushFromHex("#523634");
                _statusBadgeText.Text = "Служба недоступна";
                _statusBadgeText.Foreground = MainWindow.BrushFromHex("#D4A19C");
            }
            else if (r.Status == "ok")
            {
                _statusBadge.Background = MainWindow.BrushFromHex("#202B25");
                _statusBadge.BorderBrush = MainWindow.BrushFromHex("#3B5244");
                _statusBadgeText.Text = "\u2713 Трафик идёт через VPN";
                _statusBadgeText.Foreground = MainWindow.BrushFromHex("#A8C4B2");
            }
            else if (r.Status == "warn")
            {
                _statusBadge.Background = MainWindow.BrushFromHex("#29231B");
                _statusBadge.BorderBrush = MainWindow.BrushFromHex("#544632");
                _statusBadgeText.Text = "! Обнаружен прямой трафик в обход VPN";
                _statusBadgeText.Foreground = MainWindow.BrushFromHex("#D8C3A0");
            }
            else if (r.Status == "off")
            {
                _statusBadge.Background = MainWindow.BrushFromHex("#202327");
                _statusBadge.BorderBrush = MainWindow.BrushFromHex("#383D45");
                _statusBadgeText.Text = "VPN выключен";
                _statusBadgeText.Foreground = MainWindow.BrushFromHex("#8E9299");
            }
            else
            {
                _statusBadge.Background = MainWindow.BrushFromHex("#202327");
                _statusBadge.BorderBrush = MainWindow.BrushFromHex("#2E333B");
                _statusBadgeText.Text = "Нет активных внешних соединений";
                _statusBadgeText.Foreground = MainWindow.BrushFromHex("#DEDAD2");
            }

            _summaryText.Text = string.IsNullOrEmpty(r.Summary) ? "Нет данных." : r.Summary;
            _hintText.Text = string.IsNullOrEmpty(r.Hint) ? "" : r.Hint;

            if (r.SampleDirect != null && r.SampleDirect.Count > 0)
            {
                _samplesLbl.Visibility = Visibility.Visible;
                _samplesText.Visibility = Visibility.Visible;
                _samplesText.Text = string.Join(", ", r.SampleDirect.ToArray());
            }
            else
            {
                _samplesLbl.Visibility = Visibility.Collapsed;
                _samplesText.Visibility = Visibility.Collapsed;
            }

            bool showFix = (_onAutoFix != null && r.Ok && (r.Status == "warn" || r.Status == "off" || r.Direct > 0));
            _fixBtn.Visibility = showFix ? Visibility.Visible : Visibility.Collapsed;
        }

        private void FixBtn_Click(object sender, RoutedEventArgs e)
        {
            if (_onAutoFix == null) return;
            _fixBtn.IsEnabled = false;
            _refreshBtn.IsEnabled = false;
            _statusBadge.Background = MainWindow.BrushFromHex("#29231B");
            _statusBadge.BorderBrush = MainWindow.BrushFromHex("#544632");
            _statusBadgeText.Text = "Чиним маршруты и перезапускаем программу...";
            _statusBadgeText.Foreground = MainWindow.BrushFromHex("#D8C3A0");

            Task.Factory.StartNew(delegate()
            {
                return _onAutoFix();
            }).ContinueWith(delegate(Task<AppDiagResult> t)
            {
                this.Dispatcher.BeginInvoke(new Action(delegate()
                {
                    if (_closed) return;
                    _fixBtn.IsEnabled = true;
                    _refreshBtn.IsEnabled = true;
                    if (t.Exception == null && t.Result != null && t.Result.Ok)
                    {
                        ApplyDiagResult(t.Result);
                    }
                    else
                    {
                        _statusBadge.Background = MainWindow.BrushFromHex("#281D1D");
                        _statusBadge.BorderBrush = MainWindow.BrushFromHex("#523634");
                        _statusBadgeText.Text = "Не удалось починить (служба не ответила или занята)";
                        _statusBadgeText.Foreground = MainWindow.BrushFromHex("#D4A19C");
                    }
                }));
            });
        }

        private void RefreshBtn_Click(object sender, RoutedEventArgs e)
        {
            if (_onRefresh == null) return;
            _refreshBtn.IsEnabled = false;
            if (_fixBtn != null) _fixBtn.IsEnabled = false;
            Task.Factory.StartNew(delegate()
            {
                return _onRefresh();
            }).ContinueWith(delegate(Task<AppDiagResult> t)
            {
                this.Dispatcher.BeginInvoke(new Action(delegate()
                {
                    if (_closed) return;
                    _refreshBtn.IsEnabled = true;
                    if (_fixBtn != null) _fixBtn.IsEnabled = true;
                    if (t.Exception == null && t.Result != null)
                    {
                        ApplyDiagResult(t.Result);
                    }
                }));
            });
        }
    }

    public class AppAutoFixResult
    {
        public bool Ok;
        public bool Relaunch;
        public string Exe = "";
        public string Mode = "";
        public int Port;
        public int HttpPort;
        public int Killed;
        public string Message = "";
    }

    public class SubscriptionsDialog : Window
    {
        private Func<string, string, string, int, string> _apiCall;
        private Action _onProfileActivated;
        private ControlTemplate _flatBtnTemplate;
        private ControlTemplate _checkBoxTemplate;
        private ControlTemplate _smallBtnTemplate;
        private string _activeProfileId = "";
        private string _preferredProfileId = "";
        private string _selectedSubId = "";
        private volatile bool _busy;
        private bool _closed = false;

        private WpfTextBox _urlBox;
        private WpfTextBox _searchBox;
        private WpfCheckBox _selectAllBox;
        private WpfButton _addBtn;
        private WrapPanel _subPillsPanel;
        private Border _subMetaCard;
        private TextBlock _subMetaTitle;
        private TextBlock _subMetaStats;
        private WpfButton _refreshBtn;
        private WpfButton _probeBtn;
        private WpfButton _autoBtn;
        private WpfButton _delSubBtn;
        private WpfButton _delSelectedBtn;
        private TextBlock _delSelectedBtnText;
        private WpfButton _delRuBtn;
        private TextBlock _delRuBtnText;
        private WpfButton _restoreBtn;
        private TextBlock _restoreBtnText;
        private StackPanel _nodesStack;
        private TextBlock _statusLabel;

        private HashSet<string> _selectedKeys = new HashSet<string>(StringComparer.Ordinal);
        public List<SubscriptionItem> Subscriptions = new List<SubscriptionItem>();
        public bool ProfileChanged;

        public SubscriptionsDialog(Window owner, ControlTemplate flatBtnTemplate, string activeProfileId, string preferredProfileId,
            Func<string, string, string, int, string> apiCall, Action onProfileActivated)
        {
            this.Owner = owner;
            this.Title = "Подписки VPN";
            this.Width = 560;
            this.SizeToContent = SizeToContent.Height;
            this.ResizeMode = ResizeMode.NoResize;
            this.WindowStyle = WindowStyle.None;
            this.AllowsTransparency = true;
            this.Background = WpfBrushes.Transparent;
            this.WindowStartupLocation = (owner != null && owner.IsVisible) ? WindowStartupLocation.CenterOwner : WindowStartupLocation.CenterScreen;
            this.FontFamily = new System.Windows.Media.FontFamily("Segoe UI");

            _flatBtnTemplate = flatBtnTemplate;
            _activeProfileId = activeProfileId ?? "";
            _preferredProfileId = preferredProfileId ?? "";
            _apiCall = apiCall;
            _onProfileActivated = onProfileActivated;

            string cbXaml =
                "<ControlTemplate xmlns=\"http://schemas.microsoft.com/winfx/2006/xaml/presentation\" xmlns:x=\"http://schemas.microsoft.com/winfx/2006/xaml\" TargetType=\"CheckBox\">" +
                "<StackPanel Orientation=\"Horizontal\" VerticalAlignment=\"Center\" Cursor=\"Hand\">" +
                "<Border x:Name=\"box\" Width=\"15\" Height=\"15\" CornerRadius=\"4\" Background=\"#23272E\" BorderBrush=\"#3B424D\" BorderThickness=\"1\" VerticalAlignment=\"Center\">" +
                "<Path x:Name=\"chk\" Data=\"M 3,7.5 L 6.2,10.8 L 11.8,4.2\" Stroke=\"#181A1D\" StrokeThickness=\"2\" StrokeStartLineCap=\"Round\" StrokeEndLineCap=\"Round\" StrokeLineJoin=\"Round\" Visibility=\"Collapsed\"/>" +
                "</Border>" +
                "<ContentPresenter Margin=\"6,0,0,0\" VerticalAlignment=\"Center\"/>" +
                "</StackPanel>" +
                "<ControlTemplate.Triggers>" +
                "<Trigger Property=\"IsChecked\" Value=\"True\">" +
                "<Setter TargetName=\"box\" Property=\"Background\" Value=\"#7C9E89\"/>" +
                "<Setter TargetName=\"box\" Property=\"BorderBrush\" Value=\"#93B5A0\"/>" +
                "<Setter TargetName=\"chk\" Property=\"Visibility\" Value=\"Visible\"/>" +
                "</Trigger>" +
                "<Trigger Property=\"IsMouseOver\" Value=\"True\"><Setter TargetName=\"box\" Property=\"BorderBrush\" Value=\"#626C7C\"/></Trigger>" +
                "</ControlTemplate.Triggers></ControlTemplate>";
            _checkBoxTemplate = (ControlTemplate)XamlReader.Parse(cbXaml);

            string sbXaml =
                "<ControlTemplate xmlns=\"http://schemas.microsoft.com/winfx/2006/xaml/presentation\" xmlns:x=\"http://schemas.microsoft.com/winfx/2006/xaml\" TargetType=\"Button\">" +
                "<Border x:Name=\"bd\" CornerRadius=\"7\" Background=\"{TemplateBinding Background}\" BorderBrush=\"{TemplateBinding BorderBrush}\" BorderThickness=\"{TemplateBinding BorderThickness}\" Padding=\"{TemplateBinding Padding}\" SnapsToDevicePixels=\"True\">" +
                "<ContentPresenter HorizontalAlignment=\"Center\" VerticalAlignment=\"Center\"/>" +
                "</Border>" +
                "<ControlTemplate.Triggers>" +
                "<Trigger Property=\"IsMouseOver\" Value=\"True\"><Setter TargetName=\"bd\" Property=\"Opacity\" Value=\"0.88\"/></Trigger>" +
                "<Trigger Property=\"IsEnabled\" Value=\"False\"><Setter TargetName=\"bd\" Property=\"Opacity\" Value=\"0.42\"/></Trigger>" +
                "</ControlTemplate.Triggers></ControlTemplate>";
            _smallBtnTemplate = (ControlTemplate)XamlReader.Parse(sbXaml);

            Border outer = new Border();
            outer.Padding = new Thickness(4);
            outer.Background = WpfBrushes.Transparent;

            StackPanel dialogHost;
            Border card = MainWindow.CreateNordicDialogCard(out dialogHost);
            StackPanel stack = new StackPanel();
            stack.Margin = new Thickness(16, 13, 16, 15);
            dialogHost.Children.Add(stack);

            Grid hdr = new Grid();
            hdr.Background = WpfBrushes.Transparent;
            hdr.MouseLeftButtonDown += delegate(object sender, MouseButtonEventArgs e)
            {
                if (e.ChangedButton == MouseButton.Left) this.DragMove();
            };
            hdr.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            hdr.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

            TextBlock title = new TextBlock();
            title.Text = "Подписки VPN (VLESS / Trojan / Hy2)";
            title.Foreground = MainWindow.BrushFromHex("#DEDAD2");
            title.FontSize = 14.2;
            title.FontWeight = FontWeights.SemiBold;
            title.VerticalAlignment = VerticalAlignment.Center;
            Grid.SetColumn(title, 0);

            WpfButton xBtn = MainWindow.CreateDialogCloseButton();
            xBtn.Click += delegate { this.DialogResult = ProfileChanged; this.Close(); };
            Grid.SetColumn(xBtn, 1);
            hdr.Children.Add(title);
            hdr.Children.Add(xBtn);
            stack.Children.Add(hdr);

            TextBlock subHint = new TextBlock();
            subHint.Text = "Подписка и список удалённых серверов хранятся локально на вашем ПК и не попадают в GitHub.";
            subHint.Foreground = MainWindow.BrushFromHex("#8E9299");
            subHint.FontSize = 10.6;
            subHint.TextWrapping = TextWrapping.Wrap;
            subHint.Margin = new Thickness(0, 3, 0, 10);
            stack.Children.Add(subHint);

            Grid addRow = new Grid();
            addRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            addRow.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

            _urlBox = new WpfTextBox();
            _urlBox.Height = 30;
            _urlBox.Padding = new Thickness(9, 5, 9, 5);
            _urlBox.Background = MainWindow.BrushFromHex("#141619");
            _urlBox.Foreground = MainWindow.BrushFromHex("#DEDAD2");
            _urlBox.CaretBrush = MainWindow.BrushFromHex("#A8C4B2");
            _urlBox.BorderBrush = MainWindow.BrushFromHex("#2E333B");
            _urlBox.BorderThickness = new Thickness(1);
            _urlBox.FontSize = 11.4;
            _urlBox.ToolTip = "Вставьте https:// ссылку на подписку (Base64 / vless / trojan / hysteria2)";
            _urlBox.VerticalContentAlignment = VerticalAlignment.Center;
            _addBtn = new WpfButton();
            _addBtn.Template = _flatBtnTemplate ?? _smallBtnTemplate;
            _addBtn.Content = new TextBlock { Text = "+ Добавить", Foreground = MainWindow.BrushFromHex("#A8C4B2"), FontSize = 11.2, FontWeight = FontWeights.SemiBold };
            _addBtn.Background = MainWindow.BrushFromHex("#202B25");
            _addBtn.BorderBrush = MainWindow.BrushFromHex("#3B5244");
            _addBtn.BorderThickness = new Thickness(1);
            _addBtn.Padding = new Thickness(11, 5, 11, 5);
            _addBtn.Height = 30;
            _addBtn.Margin = new Thickness(7, 0, 0, 0);
            _addBtn.Cursor = System.Windows.Input.Cursors.Hand;
            _addBtn.Click += delegate { AddSubscriptionFromBox(); };
            Grid.SetColumn(_addBtn, 1);

            Grid urlWrap = WrapTextBoxWithHint(_urlBox, "https://... ссылка на подписку");
            Grid.SetColumn(urlWrap, 0);
            addRow.Children.Add(urlWrap);
            addRow.Children.Add(_addBtn);
            stack.Children.Add(addRow);

            _subPillsPanel = new WrapPanel();
            _subPillsPanel.Margin = new Thickness(0, 9, 0, 0);
            stack.Children.Add(_subPillsPanel);

            _subMetaCard = MainWindow.CreateGlassCardBorder(10, new Thickness(10, 7, 10, 7));
            _subMetaCard.Margin = new Thickness(0, 6, 0, 0);
            _subMetaCard.Visibility = Visibility.Collapsed;

            Grid metaGrid = new Grid();
            metaGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            metaGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

            StackPanel metaLeft = new StackPanel();
            metaLeft.VerticalAlignment = VerticalAlignment.Center;
            metaLeft.Margin = new Thickness(0, 0, 10, 0);
            _subMetaTitle = new TextBlock { Foreground = MainWindow.BrushFromHex("#DEDAD2"), FontSize = 12.0, FontWeight = FontWeights.SemiBold, TextTrimming = TextTrimming.CharacterEllipsis };
            _subMetaStats = new TextBlock { Foreground = MainWindow.BrushFromHex("#8E9299"), FontSize = 10.2, Margin = new Thickness(0, 1, 0, 0), TextTrimming = TextTrimming.CharacterEllipsis };
            metaLeft.Children.Add(_subMetaTitle);
            metaLeft.Children.Add(_subMetaStats);
            Grid.SetColumn(metaLeft, 0);

            StackPanel metaBtns = new StackPanel { Orientation = WpfOrientation.Horizontal, VerticalAlignment = VerticalAlignment.Center };
            _refreshBtn = MakeCompactActionBtn("\u21BB Обновить", "#252930", "#353B45", "#DEDAD2", delegate { RefreshActiveSub(); });
            _probeBtn = MakeCompactActionBtn("\u26A1 Пинг", "#252930", "#353B45", "#DEDAD2", delegate { ProbeActiveSub(); });
            _autoBtn = MakeCompactActionBtn("\u2605 Автоподбор", "#202B25", "#3B5244", "#A8C4B2", delegate { ActivateSubAuto(); });
            _autoBtn.ToolTip = "Приоритетный умный автоподбор лучшего сервера из подписки";
            _delSubBtn = MakeCompactActionBtn("\u2715", "#2B2021", "#4A3234", "#D4A19C", delegate { DeleteActiveSub(); });
            _delSubBtn.ToolTip = "Удалить всю подписку";
            _refreshBtn.Margin = new Thickness(0, 0, 5, 0);
            _probeBtn.Margin = new Thickness(0, 0, 5, 0);
            _autoBtn.Margin = new Thickness(0, 0, 5, 0);
            metaBtns.Children.Add(_refreshBtn);
            metaBtns.Children.Add(_probeBtn);
            metaBtns.Children.Add(_autoBtn);
            metaBtns.Children.Add(_delSubBtn);
            Grid.SetColumn(metaBtns, 1);

            metaGrid.Children.Add(metaLeft);
            metaGrid.Children.Add(metaBtns);
            _subMetaCard.Child = metaGrid;
            stack.Children.Add(_subMetaCard);

            Grid filterRow = new Grid();
            filterRow.Margin = new Thickness(0, 8, 0, 0);
            filterRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            filterRow.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

            _searchBox = new WpfTextBox();
            _searchBox.Height = 27;
            _searchBox.Padding = new Thickness(8, 3, 8, 3);
            _searchBox.Background = MainWindow.BrushFromHex("#141619");
            _searchBox.Foreground = MainWindow.BrushFromHex("#DEDAD2");
            _searchBox.CaretBrush = MainWindow.BrushFromHex("#A8C4B2");
            _searchBox.BorderBrush = MainWindow.BrushFromHex("#2A2E36");
            _searchBox.BorderThickness = new Thickness(1);
            _searchBox.FontSize = 11.0;
            _searchBox.ToolTip = "Фильтр по названию, стране или протоколу (например: Нидерланды, Trojan, RU)";
            _searchBox.VerticalContentAlignment = VerticalAlignment.Center;
            _searchBox.TextChanged += delegate { RebuildNodesList(); };
            Grid searchWrap = WrapTextBoxWithHint(_searchBox, "Поиск по названию, стране или протоколу...");
            Grid.SetColumn(searchWrap, 0);

            _selectAllBox = new WpfCheckBox();
            _selectAllBox.Template = _checkBoxTemplate;
            _selectAllBox.Content = new TextBlock { Text = "Все", Foreground = MainWindow.BrushFromHex("#9AA0A8"), FontSize = 10.8 };
            _selectAllBox.Margin = new Thickness(8, 0, 0, 0);
            _selectAllBox.VerticalAlignment = VerticalAlignment.Center;
            _selectAllBox.Click += delegate { ToggleSelectAllVisible(); };
            Grid.SetColumn(_selectAllBox, 1);

            filterRow.Children.Add(searchWrap);
            filterRow.Children.Add(_selectAllBox);
            stack.Children.Add(filterRow);

            WrapPanel bulkBar = new WrapPanel();
            bulkBar.Margin = new Thickness(0, 6, 0, 0);

            _delSelectedBtnText = new TextBlock { Text = "Удалить выбранные (0)", Foreground = MainWindow.BrushFromHex("#D4A19C"), FontSize = 10.6, FontWeight = FontWeights.Medium };
            _delSelectedBtn = new WpfButton { Template = _smallBtnTemplate, Content = _delSelectedBtnText, Background = MainWindow.BrushFromHex("#2A2022"), BorderBrush = MainWindow.BrushFromHex("#4B3336"), BorderThickness = new Thickness(1), Padding = new Thickness(8, 4, 8, 4), Margin = new Thickness(0, 0, 6, 0), IsEnabled = false, Cursor = System.Windows.Input.Cursors.Hand };
            _delSelectedBtn.Click += delegate { ExcludeSelectedNodes(); };

            _delRuBtnText = new TextBlock { Text = "Удалить РФ (0)", Foreground = MainWindow.BrushFromHex("#D8C3A0"), FontSize = 10.6, FontWeight = FontWeights.SemiBold };
            _delRuBtn = new WpfButton { Template = _smallBtnTemplate, Content = _delRuBtnText, Background = MainWindow.BrushFromHex("#28231B"), BorderBrush = MainWindow.BrushFromHex("#4E422F"), BorderThickness = new Thickness(1), Padding = new Thickness(8, 4, 8, 4), Margin = new Thickness(0, 0, 6, 0), Visibility = Visibility.Collapsed, Cursor = System.Windows.Input.Cursors.Hand };
            _delRuBtn.ToolTip = "Удалить все российские серверы из подписки — они не будут выбираться и автоподбором";
            _delRuBtn.Click += delegate { ExcludeAllRuNodes(); };

            _restoreBtnText = new TextBlock { Text = "Вернуть скрытые (0)", Foreground = MainWindow.BrushFromHex("#9AA0A8"), FontSize = 10.6 };
            _restoreBtn = new WpfButton { Template = _smallBtnTemplate, Content = _restoreBtnText, Background = MainWindow.BrushFromHex("#22252B"), BorderBrush = MainWindow.BrushFromHex("#333842"), BorderThickness = new Thickness(1), Padding = new Thickness(8, 4, 8, 4), Visibility = Visibility.Collapsed, Cursor = System.Windows.Input.Cursors.Hand };
            _restoreBtn.Click += delegate { RestoreExcludedNodes(); };

            bulkBar.Children.Add(_delSelectedBtn);
            bulkBar.Children.Add(_delRuBtn);
            bulkBar.Children.Add(_restoreBtn);
            stack.Children.Add(bulkBar);

            Border listCard = MainWindow.CreateGlassCardBorder(10, new Thickness(6, 4, 4, 4));
            listCard.Margin = new Thickness(0, 7, 0, 0);
            listCard.Height = 250;

            ScrollViewer sv = new ScrollViewer();
            sv.VerticalScrollBarVisibility = ScrollBarVisibility.Auto;
            sv.HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled;
            _nodesStack = new StackPanel();
            _nodesStack.Margin = new Thickness(0, 0, 4, 0);
            sv.Content = _nodesStack;
            listCard.Child = sv;
            stack.Children.Add(listCard);

            _statusLabel = new TextBlock();
            _statusLabel.Text = "Загрузка подписок...";
            _statusLabel.Foreground = MainWindow.BrushFromHex("#8E9299");
            _statusLabel.FontSize = 10.6;
            _statusLabel.Margin = new Thickness(2, 8, 2, 0);
            _statusLabel.TextTrimming = TextTrimming.CharacterEllipsis;
            stack.Children.Add(_statusLabel);

            outer.Child = card;
            this.Content = outer;

            this.Closed += delegate { _closed = true; };
            this.Loaded += delegate
            {
                if (_apiCall != null && Subscriptions.Count == 0)
                {
                    LoadSubscriptionsAsync();
                }
            };
        }

        private static Grid WrapTextBoxWithHint(WpfTextBox tb, string hint)
        {
            Grid g = new Grid();
            TextBlock ph = new TextBlock();
            ph.Text = hint;
            ph.Foreground = MainWindow.BrushFromHex("#5C6370");
            ph.FontSize = tb.FontSize;
            ph.Margin = new Thickness(tb.Padding.Left + 2, 0, 8, 0);
            ph.VerticalAlignment = VerticalAlignment.Center;
            ph.IsHitTestVisible = false;
            ph.TextTrimming = TextTrimming.CharacterEllipsis;
            ph.Visibility = string.IsNullOrEmpty(tb.Text) ? Visibility.Visible : Visibility.Collapsed;
            tb.TextChanged += delegate
            {
                ph.Visibility = string.IsNullOrEmpty(tb.Text) ? Visibility.Visible : Visibility.Collapsed;
            };
            g.Children.Add(tb);
            g.Children.Add(ph);
            return g;
        }

        private static string FormatShortSubTime(string iso)
        {
            if (string.IsNullOrEmpty(iso)) return "";
            DateTime dt;
            if (DateTime.TryParse(iso, CultureInfo.InvariantCulture, DateTimeStyles.AssumeLocal, out dt))
            {
                return dt.ToString("dd.MM HH:mm", CultureInfo.InvariantCulture);
            }
            return (iso.Length > 16) ? iso.Substring(0, 16) : iso;
        }

        private WpfButton MakeCompactActionBtn(string text, string bgHex, string bdHex, string fgHex, Action onClick)
        {
            WpfButton btn = new WpfButton();
            btn.Template = _smallBtnTemplate;
            btn.Content = new TextBlock { Text = text, Foreground = MainWindow.BrushFromHex(fgHex), FontSize = 10.4, FontWeight = FontWeights.Medium };
            btn.Background = MainWindow.BrushFromHex(bgHex);
            btn.BorderBrush = MainWindow.BrushFromHex(bdHex);
            btn.BorderThickness = new Thickness(1);
            btn.Padding = new Thickness(7, 3.5, 7, 3.5);
            btn.Cursor = System.Windows.Input.Cursors.Hand;
            btn.Click += delegate { if (onClick != null) onClick(); };
            return btn;
        }

        public static List<SubscriptionItem> ParseSubscriptionsListJson(string json)
        {
            List<SubscriptionItem> list = new List<SubscriptionItem>();
            if (string.IsNullOrEmpty(json)) return list;
            try
            {
                JavaScriptSerializer ser = new JavaScriptSerializer();
                ser.MaxJsonLength = 8 * 1024 * 1024;
                Dictionary<string, object> root = ser.Deserialize<Dictionary<string, object>>(json);
                object subsObj;
                if (root == null || !root.TryGetValue("subscriptions", out subsObj) || !(subsObj is IEnumerable)) return list;
                foreach (object sItem in (IEnumerable)subsObj)
                {
                    Dictionary<string, object> sd = sItem as Dictionary<string, object>;
                    if (sd == null) continue;
                    SubscriptionItem sub = new SubscriptionItem();
                    sub.Id = MainWindow.GetStr(sd, "id");
                    sub.Name = MainWindow.GetStr(sd, "name");
                    sub.UrlMasked = MainWindow.GetStr(sd, "url_masked");
                    sub.UpdatedAt = MainWindow.GetStr(sd, "updated_at");
                    sub.ExcludedCount = MainWindow.GetInt(sd, "excluded_count");
                    sub.TotalCount = MainWindow.GetInt(sd, "total_count");

                    object nodesObj;
                    if (sd.TryGetValue("nodes", out nodesObj) && nodesObj is IEnumerable)
                    {
                        foreach (object nItem in (IEnumerable)nodesObj)
                        {
                            Dictionary<string, object> nd = nItem as Dictionary<string, object>;
                            if (nd == null) continue;
                            SubNodeItem node = new SubNodeItem();
                            node.Id = MainWindow.GetStr(nd, "id");
                            node.Key = MainWindow.GetStr(nd, "key");
                            node.Name = MainWindow.GetStr(nd, "name");
                            node.Scheme = MainWindow.GetStr(nd, "scheme");
                            node.Host = MainWindow.GetStr(nd, "host");
                            node.Port = MainWindow.GetInt(nd, "port");
                            node.Country = MainWindow.GetStr(nd, "country");
                            node.IsRu = MainWindow.GetBool(nd, "is_ru");
                            node.RttMs = nd.ContainsKey("rtt_ms") ? MainWindow.GetInt(nd, "rtt_ms") : -1;
                            sub.Nodes.Add(node);
                        }
                    }
                    list.Add(sub);
                }
            }
            catch { }
            return list;
        }

        private SubscriptionItem GetCurrentSub()
        {
            if (Subscriptions.Count == 0) return null;
            foreach (SubscriptionItem s in Subscriptions)
            {
                if (s.Id == _selectedSubId) return s;
            }
            _selectedSubId = Subscriptions[0].Id;
            return Subscriptions[0];
        }

        public void ApplySubscriptionsData(List<SubscriptionItem> items, string statusText, string statusHex)
        {
            Subscriptions = items ?? new List<SubscriptionItem>();
            _selectedKeys.Clear();
            if (Subscriptions.Count > 0)
            {
                if (string.IsNullOrEmpty(_selectedSubId) || GetCurrentSub() == null)
                {
                    _selectedSubId = Subscriptions[0].Id;
                }
            }
            else
            {
                _selectedSubId = "";
            }
            RebuildSubPills();
            RebuildNodesList();
            if (!string.IsNullOrEmpty(statusText))
            {
                _statusLabel.Text = statusText;
                _statusLabel.Foreground = MainWindow.BrushFromHex(statusHex ?? "#8E9299");
            }
        }

        private void SetBusy(bool busy, string msg, string hex)
        {
            _busy = busy;
            _addBtn.IsEnabled = !busy;
            _refreshBtn.IsEnabled = !busy;
            _probeBtn.IsEnabled = !busy;
            _autoBtn.IsEnabled = !busy;
            _delSubBtn.IsEnabled = !busy;
            _delRuBtn.IsEnabled = !busy;
            _restoreBtn.IsEnabled = !busy;
            if (!busy) UpdateBulkButtonsState();
            else _delSelectedBtn.IsEnabled = false;
            if (!string.IsNullOrEmpty(msg))
            {
                _statusLabel.Text = msg;
                _statusLabel.Foreground = MainWindow.BrushFromHex(hex ?? "#C2A679");
            }
        }

        private void RunSubsApi(string method, string path, string bodyJson, string waitMsg, string okMsg)
        {
            if (_busy || _closed || _apiCall == null) return;
            SetBusy(true, waitMsg, "#C2A679");
            Task.Factory.StartNew(delegate()
            {
                return _apiCall(method, path, bodyJson, 25000);
            }).ContinueWith(delegate(Task<string> t)
            {
                this.Dispatcher.BeginInvoke(new Action(delegate()
                {
                    if (_closed) return;
                    string raw = (t.Exception == null) ? t.Result : "";
                    SetBusy(false, "", "#8E9299");
                    if (string.IsNullOrEmpty(raw))
                    {
                        _statusLabel.Text = "Не удалось выполнить запрос (проверьте ссылку или интернет)";
                        _statusLabel.Foreground = MainWindow.BrushFromHex("#D4A19C");
                        return;
                    }
                    List<SubscriptionItem> parsed = ParseSubscriptionsListJson(raw);
                    ApplySubscriptionsData(parsed, okMsg, "#A8C4B2");
                }));
            });
        }

        private void LoadSubscriptionsAsync()
        {
            RunSubsApi("GET", "/subscriptions", null, "Загружаем подписки...", "");
        }

        private void AddSubscriptionFromBox()
        {
            string url = (_urlBox.Text ?? "").Trim();
            if (string.IsNullOrEmpty(url) || (!url.StartsWith("http://", StringComparison.OrdinalIgnoreCase) && !url.StartsWith("https://", StringComparison.OrdinalIgnoreCase)))
            {
                _statusLabel.Text = "Введите корректную http:// или https:// ссылку подписки";
                _statusLabel.Foreground = MainWindow.BrushFromHex("#D4A19C");
                return;
            }
            string body = "{\"url\":\"" + MainWindow.EscapeJson(url) + "\"}";
            _urlBox.Text = "";
            RunSubsApi("POST", "/subscriptions/add", body, "Загружаем и разбираем серверы подписки...", "Подписка добавлена");
        }

        private void RefreshActiveSub()
        {
            SubscriptionItem cur = GetCurrentSub();
            if (cur == null) return;
            RunSubsApi("POST", "/subscriptions/refresh", "{\"id\":\"" + MainWindow.EscapeJson(cur.Id) + "\"}", "Обновляем список серверов...", "Список серверов обновлён (скрытые остались скрыты)");
        }

        private void ProbeActiveSub()
        {
            SubscriptionItem cur = GetCurrentSub();
            if (cur == null) return;
            RunSubsApi("POST", "/subscriptions/probe", "{\"sub_id\":\"" + MainWindow.EscapeJson(cur.Id) + "\"}", "Замеряем задержку до серверов...", "Пинг серверов обновлён");
        }

        private bool IsSubAffected(SubscriptionItem cur)
        {
            if (cur == null) return false;
            string prefix = "sub_" + cur.Id + "_";
            if (_activeProfileId.StartsWith(prefix, StringComparison.Ordinal) ||
                _preferredProfileId.StartsWith(prefix, StringComparison.Ordinal) ||
                _preferredProfileId == ("sub_auto_" + cur.Id))
            {
                return true;
            }
            foreach (SubNodeItem n in cur.Nodes)
            {
                if (n.Id == _activeProfileId || n.Id == _preferredProfileId) return true;
            }
            return false;
        }

        private void DeleteActiveSub()
        {
            SubscriptionItem cur = GetCurrentSub();
            if (cur == null) return;
            if (IsSubAffected(cur)) ProfileChanged = true;
            RunSubsApi("POST", "/subscriptions/delete", "{\"id\":\"" + MainWindow.EscapeJson(cur.Id) + "\"}", "Удаляем подписку...", "Подписка удалена");
        }

        private void RestoreExcludedNodes()
        {
            SubscriptionItem cur = GetCurrentSub();
            if (cur == null) return;
            RunSubsApi("POST", "/subscriptions/nodes/restore", "{\"sub_id\":\"" + MainWindow.EscapeJson(cur.Id) + "\"}", "Возвращаем скрытые серверы...", "Все скрытые серверы восстановлены");
        }

        private void ExcludeKeys(List<string> keys, string waitMsg, string doneMsg)
        {
            SubscriptionItem cur = GetCurrentSub();
            if (cur == null || keys == null || keys.Count == 0) return;
            StringBuilder sb = new StringBuilder();
            sb.Append("{\"sub_id\":\"").Append(MainWindow.EscapeJson(cur.Id)).Append("\",\"keys\":[");
            for (int i = 0; i < keys.Count; i++)
            {
                if (i > 0) sb.Append(",");
                sb.Append("\"").Append(MainWindow.EscapeJson(keys[i])).Append("\"");
            }
            sb.Append("]}");
            HashSet<string> keySet = new HashSet<string>(keys, StringComparer.Ordinal);
            bool affected = false;
            foreach (SubNodeItem n in cur.Nodes)
            {
                if (keySet.Contains(n.Key) && (n.Id == _activeProfileId || n.Id == _preferredProfileId))
                {
                    affected = true;
                    break;
                }
            }
            if (!affected && keys.Count >= cur.Nodes.Count && _preferredProfileId == ("sub_auto_" + cur.Id))
            {
                affected = true;
            }
            if (affected) ProfileChanged = true;
            RunSubsApi("POST", "/subscriptions/nodes/exclude", sb.ToString(), waitMsg, doneMsg);
        }

        private void ExcludeSelectedNodes()
        {
            if (_selectedKeys.Count == 0) return;
            List<string> ks = new List<string>(_selectedKeys);
            ExcludeKeys(ks, "Удаляем выбранные серверы (" + ks.Count + ")...", "Удалено серверов: " + ks.Count + " (исключены из автоподбора)");
        }

        private void ExcludeAllRuNodes()
        {
            SubscriptionItem cur = GetCurrentSub();
            if (cur == null) return;
            List<string> ks = new List<string>();
            foreach (SubNodeItem n in cur.Nodes)
            {
                if (n.IsRu) ks.Add(n.Key);
            }
            if (ks.Count == 0) return;
            ExcludeKeys(ks, "Удаляем российские серверы (" + ks.Count + ")...", "Все серверы РФ удалены (" + ks.Count + ")");
        }

        private void ActivateProfileId(string profileId, string waitMsg, string okMsg)
        {
            if (_busy || _closed || _apiCall == null) return;
            SetBusy(true, waitMsg, "#C2A679");
            string body = "{\"profile\":\"" + MainWindow.EscapeJson(profileId) + "\",\"auto_connect\":true}";
            Task.Factory.StartNew(delegate()
            {
                return _apiCall("POST", "/config/profile", body, 35000);
            }).ContinueWith(delegate(Task<string> t)
            {
                this.Dispatcher.BeginInvoke(new Action(delegate()
                {
                    if (_closed) return;
                    SetBusy(false, "", "#8E9299");
                    string raw = (t.Exception == null) ? t.Result : "";
                    if (!string.IsNullOrEmpty(raw))
                    {
                        _preferredProfileId = profileId;
                        ProfileChanged = true;
                        DaemonStatus ds = MainWindow.ParseStatusJsonPublic(raw);
                        if (ds != null && ds.Online) _activeProfileId = ds.ActiveProfile ?? "";
                        RebuildNodesList();
                        string finalMsg = okMsg;
                        string msgHex = "#A8C4B2";
                        if (ds != null && ds.Online)
                        {
                            if (profileId.StartsWith("sub_auto_", StringComparison.Ordinal))
                            {
                                if (!string.IsNullOrEmpty(ds.ActiveProfile) && ds.ActiveProfile.StartsWith("sub_", StringComparison.Ordinal))
                                {
                                    finalMsg = "Автоподбор подключил: " + (string.IsNullOrEmpty(ds.ActiveProfileLabel) ? ds.ActiveProfile : ds.ActiveProfileLabel);
                                }
                                else
                                {
                                    finalMsg = "Серверы подписки не ответили \u2014 активен встроенный канал";
                                    msgHex = "#D8C3A0";
                                }
                            }
                            else if (!string.IsNullOrEmpty(ds.ActiveProfile) && ds.ActiveProfile != profileId)
                            {
                                finalMsg = "Сервер не ответил \u2014 подключён: " + (string.IsNullOrEmpty(ds.ActiveProfileLabel) ? ds.ActiveProfile : ds.ActiveProfileLabel);
                                msgHex = "#D8C3A0";
                            }
                        }
                        _statusLabel.Text = finalMsg;
                        _statusLabel.Foreground = MainWindow.BrushFromHex(msgHex);
                        if (_onProfileActivated != null) _onProfileActivated();
                    }
                    else
                    {
                        _statusLabel.Text = "Не удалось переключить сервер (превышен таймаут)";
                        _statusLabel.Foreground = MainWindow.BrushFromHex("#D4A19C");
                    }
                }));
            });
        }

        private void ActivateSubAuto()
        {
            SubscriptionItem cur = GetCurrentSub();
            if (cur == null || cur.Nodes.Count == 0) return;
            ActivateProfileId("sub_auto_" + cur.Id, "Запускаем автоподбор быстрого сервера в «" + cur.Name + "»...", "Автоподбор подписки «" + cur.Name + "» включён");
        }

        private void RebuildSubPills()
        {
            _subPillsPanel.Children.Clear();
            if (Subscriptions.Count == 0)
            {
                _subMetaCard.Visibility = Visibility.Collapsed;
                return;
            }
            foreach (SubscriptionItem s in Subscriptions)
            {
                bool active = (s.Id == _selectedSubId);
                string capId = s.Id;
                WpfButton pill = MakeCompactActionBtn(
                    s.Name + " (" + s.Nodes.Count + ")",
                    active ? "#202B25" : "#202327",
                    active ? "#7C9E89" : "#2E333B",
                    active ? "#A8C4B2" : "#DEDAD2",
                    delegate
                    {
                        _selectedSubId = capId;
                        _selectedKeys.Clear();
                        RebuildSubPills();
                        RebuildNodesList();
                    });
                pill.Margin = new Thickness(0, 0, 6, 4);
                _subPillsPanel.Children.Add(pill);
            }
        }

        private List<SubNodeItem> GetVisibleNodes(SubscriptionItem cur)
        {
            List<SubNodeItem> res = new List<SubNodeItem>();
            if (cur == null) return res;
            string q = (_searchBox.Text ?? "").Trim().ToLowerInvariant();
            foreach (SubNodeItem n in cur.Nodes)
            {
                if (!string.IsNullOrEmpty(q))
                {
                    bool hit = (n.Name != null && n.Name.ToLowerInvariant().IndexOf(q) >= 0) ||
                               (n.Country != null && n.Country.ToLowerInvariant().IndexOf(q) >= 0) ||
                               (n.Scheme != null && n.Scheme.ToLowerInvariant().IndexOf(q) >= 0);
                    if (!hit) continue;
                }
                res.Add(n);
            }
            return res;
        }

        private void ToggleSelectAllVisible()
        {
            SubscriptionItem cur = GetCurrentSub();
            if (cur == null) return;
            List<SubNodeItem> vis = GetVisibleNodes(cur);
            bool wantChecked = (_selectAllBox.IsChecked == true);
            foreach (SubNodeItem n in vis)
            {
                if (wantChecked) _selectedKeys.Add(n.Key);
                else _selectedKeys.Remove(n.Key);
            }
            RebuildNodesList();
        }

        private void UpdateBulkButtonsState()
        {
            SubscriptionItem cur = GetCurrentSub();
            int selCount = _selectedKeys.Count;
            _delSelectedBtnText.Text = "Удалить выбранные (" + selCount + ")";
            _delSelectedBtn.IsEnabled = (!_busy && selCount > 0);

            int ruCount = 0;
            if (cur != null)
            {
                foreach (SubNodeItem n in cur.Nodes) { if (n.IsRu) ruCount++; }
            }
            _delRuBtnText.Text = "Удалить РФ (" + ruCount + ")";
            _delRuBtn.Visibility = (ruCount > 0) ? Visibility.Visible : Visibility.Collapsed;

            int exclCount = (cur != null) ? cur.ExcludedCount : 0;
            _restoreBtnText.Text = "Вернуть скрытые (" + exclCount + ")";
            _restoreBtn.Visibility = (exclCount > 0) ? Visibility.Visible : Visibility.Collapsed;

            if (_selectAllBox != null)
            {
                List<SubNodeItem> vis = GetVisibleNodes(cur);
                bool allVis = (vis.Count > 0);
                foreach (SubNodeItem n in vis)
                {
                    if (!_selectedKeys.Contains(n.Key)) { allVis = false; break; }
                }
                _selectAllBox.IsChecked = allVis;
            }
        }

        private void RebuildNodesList()
        {
            _nodesStack.Children.Clear();
            SubscriptionItem cur = GetCurrentSub();
            if (cur == null)
            {
                if (_selectAllBox != null) _selectAllBox.IsChecked = false;
                _subMetaCard.Visibility = Visibility.Collapsed;
                TextBlock empty = new TextBlock { Text = "Пока нет добавленных подписок. Вставьте ссылку сверху и нажмите «+ Добавить».", Foreground = MainWindow.BrushFromHex("#8E9299"), FontSize = 11.2, Margin = new Thickness(6, 12, 6, 12), TextWrapping = TextWrapping.Wrap };
                _nodesStack.Children.Add(empty);
                UpdateBulkButtonsState();
                return;
            }

            _subMetaCard.Visibility = Visibility.Visible;
            _subMetaTitle.Text = cur.Name;
            string shortTs = FormatShortSubTime(cur.UpdatedAt);
            _subMetaStats.Text = cur.Nodes.Count + " серв." +
                ((cur.ExcludedCount > 0) ? (" \u2022 скрыто " + cur.ExcludedCount) : "") +
                ((!string.IsNullOrEmpty(shortTs)) ? (" \u2022 " + shortTs) : "");
            bool isAutoThisSub = (_preferredProfileId == ("sub_auto_" + cur.Id));
            TextBlock autoTb = _autoBtn.Content as TextBlock;
            if (autoTb != null) autoTb.Text = isAutoThisSub ? "\u2713 Автоподбор" : "\u2605 Автоподбор";

            List<SubNodeItem> vis = GetVisibleNodes(cur);
            if (vis.Count == 0)
            {
                if (_selectAllBox != null) _selectAllBox.IsChecked = false;
                _nodesStack.Children.Add(new TextBlock { Text = "Нет серверов по текущему фильтру.", Foreground = MainWindow.BrushFromHex("#8E9299"), FontSize = 11.0, Margin = new Thickness(6, 10, 6, 10) });
                UpdateBulkButtonsState();
                return;
            }

            for (int i = 0; i < vis.Count; i++)
            {
                SubNodeItem n = vis[i];
                if (i > 0)
                {
                    _nodesStack.Children.Add(new Border { Height = 1, Background = MainWindow.BrushFromHex("#24282E"), Margin = new Thickness(4, 1, 4, 1) });
                }
                bool isActive = (_activeProfileId == n.Id || _preferredProfileId == n.Id);

                Grid row = new Grid();
                row.Margin = new Thickness(4, 4, 4, 4);
                row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
                row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
                row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

                WpfCheckBox chk = new WpfCheckBox();
                chk.Template = _checkBoxTemplate;
                chk.IsChecked = _selectedKeys.Contains(n.Key);
                chk.Margin = new Thickness(0, 0, 6, 0);
                chk.VerticalAlignment = VerticalAlignment.Center;
                string capKey = n.Key;
                chk.Click += delegate
                {
                    if (chk.IsChecked == true) _selectedKeys.Add(capKey);
                    else _selectedKeys.Remove(capKey);
                    UpdateBulkButtonsState();
                };
                Grid.SetColumn(chk, 0);

                StackPanel mid = new StackPanel { Orientation = WpfOrientation.Horizontal, VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(0, 0, 6, 0) };
                if (isActive)
                {
                    mid.Children.Add(new Ellipse { Width = 6.5, Height = 6.5, Fill = MainWindow.BrushFromHex("#7C9E89"), Margin = new Thickness(0, 0, 6, 0), VerticalAlignment = VerticalAlignment.Center });
                }
                TextBlock nm = new TextBlock
                {
                    Text = n.Name,
                    Foreground = MainWindow.BrushFromHex(isActive ? "#A8C4B2" : "#DEDAD2"),
                    FontSize = 11.2,
                    FontWeight = isActive ? FontWeights.SemiBold : FontWeights.Normal,
                    MaxWidth = 228,
                    TextTrimming = TextTrimming.CharacterEllipsis,
                    VerticalAlignment = VerticalAlignment.Center
                };
                mid.Children.Add(nm);

                Border protoPill = new Border { Background = MainWindow.BrushFromHex("#22262D"), BorderBrush = MainWindow.BrushFromHex("#303640"), BorderThickness = new Thickness(1), CornerRadius = new CornerRadius(5), Padding = new Thickness(4.5, 1, 4.5, 1), Margin = new Thickness(6, 0, 0, 0), VerticalAlignment = VerticalAlignment.Center };
                string protoTag = (n.Scheme == "hysteria2") ? "HY2" : n.Scheme.ToUpperInvariant();
                protoPill.Child = new TextBlock { Text = protoTag, Foreground = MainWindow.BrushFromHex("#8E9299"), FontSize = 9.0, FontWeight = FontWeights.SemiBold };
                mid.Children.Add(protoPill);

                if (n.IsRu)
                {
                    Border ruPill = new Border { Background = MainWindow.BrushFromHex("#2A241A"), BorderBrush = MainWindow.BrushFromHex("#52432D"), BorderThickness = new Thickness(1), CornerRadius = new CornerRadius(5), Padding = new Thickness(4.5, 1, 4.5, 1), Margin = new Thickness(4, 0, 0, 0), VerticalAlignment = VerticalAlignment.Center };
                    ruPill.Child = new TextBlock { Text = "RU", Foreground = MainWindow.BrushFromHex("#D8C3A0"), FontSize = 9.0, FontWeight = FontWeights.SemiBold };
                    mid.Children.Add(ruPill);
                }
                Grid.SetColumn(mid, 1);

                StackPanel right = new StackPanel { Orientation = WpfOrientation.Horizontal, VerticalAlignment = VerticalAlignment.Center };
                if (n.RttMs > 0)
                {
                    right.Children.Add(new TextBlock
                    {
                        Text = n.RttMs + " мс",
                        Foreground = MainWindow.BrushFromHex((n.RttMs <= 160) ? "#A8C4B2" : "#C2A679"),
                        FontSize = 10.0,
                        FontWeight = FontWeights.Medium,
                        Margin = new Thickness(0, 0, 6, 0),
                        VerticalAlignment = VerticalAlignment.Center
                    });
                }

                bool isManualPin = (_preferredProfileId == n.Id);
                bool isAutoCurrent = (!isManualPin && _activeProfileId == n.Id);
                string useLabel = isManualPin ? "Вручную \u2713" : (isAutoCurrent ? "Авто \u2713" : "Выбрать");
                SubNodeItem capNode = n;
                WpfButton useBtn = MakeCompactActionBtn(useLabel,
                    isActive ? "#202B25" : "#252930",
                    isActive ? "#3B5244" : "#353B45",
                    isActive ? "#A8C4B2" : "#DEDAD2",
                    delegate { ActivateProfileId(capNode.Id, "Подключаем сервер «" + capNode.Name + "»...", "Выбран сервер: " + capNode.Name); });
                useBtn.ToolTip = isManualPin
                    ? "Этот сервер закреплён вручную (для автовыбора нажмите «Автоподбор»)"
                    : "Закрепить этот сервер вручную";
                useBtn.Margin = new Thickness(0, 0, 4, 0);

                WpfButton delOneBtn = MakeCompactActionBtn("\u2715", "#292022", "#463134", "#D4A19C", delegate
                {
                    ExcludeKeys(new List<string> { capNode.Key }, "Удаляем сервер...", "Сервер удалён и исключён из автоподбора");
                });
                delOneBtn.ToolTip = "Удалить этот сервер";

                right.Children.Add(useBtn);
                right.Children.Add(delOneBtn);
                Grid.SetColumn(right, 2);

                row.Children.Add(chk);
                row.Children.Add(mid);
                row.Children.Add(right);
                _nodesStack.Children.Add(row);
            }

            UpdateBulkButtonsState();
        }
    }

    internal class MatteTrayColorTable : WinForms.ProfessionalColorTable
    {
        private static readonly System.Drawing.Color BgColor = System.Drawing.Color.FromArgb(24, 26, 29);       // #181A1D
        private static readonly System.Drawing.Color HoverColor = System.Drawing.Color.FromArgb(38, 42, 48);    // #262A30
        private static readonly System.Drawing.Color BorderColor = System.Drawing.Color.FromArgb(46, 51, 58);   // #2E333A
        private static readonly System.Drawing.Color HoverBorderColor = System.Drawing.Color.FromArgb(54, 59, 68);
        private static readonly System.Drawing.Color SepColor = System.Drawing.Color.FromArgb(40, 43, 48);      // #282B30

        public override System.Drawing.Color ToolStripDropDownBackground { get { return BgColor; } }
        public override System.Drawing.Color ImageMarginGradientBegin { get { return BgColor; } }
        public override System.Drawing.Color ImageMarginGradientMiddle { get { return BgColor; } }
        public override System.Drawing.Color ImageMarginGradientEnd { get { return BgColor; } }
        public override System.Drawing.Color MenuBorder { get { return BorderColor; } }
        public override System.Drawing.Color MenuItemBorder { get { return HoverBorderColor; } }
        public override System.Drawing.Color MenuItemSelected { get { return HoverColor; } }
        public override System.Drawing.Color MenuItemSelectedGradientBegin { get { return HoverColor; } }
        public override System.Drawing.Color MenuItemSelectedGradientEnd { get { return HoverColor; } }
        public override System.Drawing.Color SeparatorDark { get { return SepColor; } }
        public override System.Drawing.Color SeparatorLight { get { return SepColor; } }
        public override System.Drawing.Color CheckBackground { get { return System.Drawing.Color.FromArgb(32, 43, 37); } }
        public override System.Drawing.Color CheckSelectedBackground { get { return System.Drawing.Color.FromArgb(36, 50, 42); } }
    }

    internal class MatteTrayMenuRenderer : WinForms.ToolStripProfessionalRenderer
    {
        private static readonly System.Drawing.Color BgColor = System.Drawing.Color.FromArgb(24, 26, 29);       // #181A1D
        private static readonly System.Drawing.Color HoverColor = System.Drawing.Color.FromArgb(38, 42, 48);    // #262A30
        private static readonly System.Drawing.Color HoverBorder = System.Drawing.Color.FromArgb(52, 57, 66);   // #343942
        private static readonly System.Drawing.Color BorderColor = System.Drawing.Color.FromArgb(46, 51, 58);   // #2E333A
        private static readonly System.Drawing.Color SepColor = System.Drawing.Color.FromArgb(40, 43, 48);      // #282B30
        private static readonly System.Drawing.Color TextPrimary = System.Drawing.Color.FromArgb(222, 218, 210); // #DEDAD2
        private static readonly System.Drawing.Color TextMuted = System.Drawing.Color.FromArgb(110, 114, 120);   // #6E7278
        private static readonly System.Drawing.Color CheckBg = System.Drawing.Color.FromArgb(32, 43, 37);       // #202B25
        private static readonly System.Drawing.Color CheckBorder = System.Drawing.Color.FromArgb(59, 82, 68);   // #3B5244
        private static readonly System.Drawing.Color CheckStroke = System.Drawing.Color.FromArgb(168, 196, 178);// #A8C4B2
        private static readonly System.Drawing.Color ArrowNormal = System.Drawing.Color.FromArgb(142, 146, 153);// #8E9299

        public MatteTrayMenuRenderer() : base(new MatteTrayColorTable())
        {
            this.RoundedEdges = false;
        }

        protected override void OnRenderToolStripBackground(WinForms.ToolStripRenderEventArgs e)
        {
            using (System.Drawing.SolidBrush b = new System.Drawing.SolidBrush(BgColor))
            {
                e.Graphics.FillRectangle(b, e.AffectedBounds);
            }
        }

        protected override void OnRenderImageMargin(WinForms.ToolStripRenderEventArgs e)
        {
            using (System.Drawing.SolidBrush b = new System.Drawing.SolidBrush(BgColor))
            {
                e.Graphics.FillRectangle(b, e.AffectedBounds);
            }
        }

        protected override void OnRenderMenuItemBackground(WinForms.ToolStripItemRenderEventArgs e)
        {
            System.Drawing.Rectangle rc = new System.Drawing.Rectangle(3, 1, e.Item.Width - 6, e.Item.Height - 2);
            if (e.Item.Selected && e.Item.Enabled)
            {
                using (System.Drawing.SolidBrush fill = new System.Drawing.SolidBrush(HoverColor))
                using (System.Drawing.Pen pen = new System.Drawing.Pen(HoverBorder, 1f))
                {
                    e.Graphics.FillRectangle(fill, rc);
                    e.Graphics.DrawRectangle(pen, rc.X, rc.Y, rc.Width - 1, rc.Height - 1);
                }
            }
            else
            {
                using (System.Drawing.SolidBrush fill = new System.Drawing.SolidBrush(BgColor))
                {
                    e.Graphics.FillRectangle(fill, new System.Drawing.Rectangle(0, 0, e.Item.Width, e.Item.Height));
                }
            }
        }

        protected override void OnRenderItemText(WinForms.ToolStripItemTextRenderEventArgs e)
        {
            e.TextColor = (e.Item != null && e.Item.Enabled) ? TextPrimary : TextMuted;
            base.OnRenderItemText(e);
        }

        protected override void OnRenderItemCheck(WinForms.ToolStripItemImageRenderEventArgs e)
        {
            e.Graphics.SmoothingMode = System.Drawing.Drawing2D.SmoothingMode.AntiAlias;
            int boxSize = 14;
            int bx = e.ImageRectangle.Left + Math.Max(0, (e.ImageRectangle.Width - boxSize) / 2);
            int by = e.ImageRectangle.Top + Math.Max(0, (e.ImageRectangle.Height - boxSize) / 2);
            System.Drawing.Rectangle box = new System.Drawing.Rectangle(bx, by, boxSize, boxSize);

            using (System.Drawing.SolidBrush bg = new System.Drawing.SolidBrush(CheckBg))
            using (System.Drawing.Pen bd = new System.Drawing.Pen(CheckBorder, 1f))
            {
                e.Graphics.FillRectangle(bg, box);
                e.Graphics.DrawRectangle(bd, box);
            }

            using (System.Drawing.Pen ck = new System.Drawing.Pen(CheckStroke, 1.8f))
            {
                ck.StartCap = System.Drawing.Drawing2D.LineCap.Round;
                ck.EndCap = System.Drawing.Drawing2D.LineCap.Round;
                ck.LineJoin = System.Drawing.Drawing2D.LineJoin.Round;
                e.Graphics.DrawLines(ck, new System.Drawing.PointF[]
                {
                    new System.Drawing.PointF(bx + 3.2f, by + 7.2f),
                    new System.Drawing.PointF(bx + 5.9f, by + 10.0f),
                    new System.Drawing.PointF(bx + 10.8f, by + 4.4f)
                });
            }
        }

        protected override void OnRenderArrow(WinForms.ToolStripArrowRenderEventArgs e)
        {
            e.ArrowColor = (e.Item != null && e.Item.Selected && e.Item.Enabled) ? TextPrimary : ArrowNormal;
            base.OnRenderArrow(e);
        }

        protected override void OnRenderSeparator(WinForms.ToolStripSeparatorRenderEventArgs e)
        {
            int y = e.Item.Height / 2;
            using (System.Drawing.Pen p = new System.Drawing.Pen(SepColor, 1f))
            {
                e.Graphics.DrawLine(p, 10, y, Math.Max(10, e.Item.Width - 10), y);
            }
        }

        protected override void OnRenderToolStripBorder(WinForms.ToolStripRenderEventArgs e)
        {
            using (System.Drawing.Pen p = new System.Drawing.Pen(BorderColor, 1f))
            {
                e.Graphics.DrawRectangle(p, 0, 0, e.AffectedBounds.Width - 1, e.AffectedBounds.Height - 1);
            }
        }
    }

    public class MainWindow : Window
    {
        private const string BaseDir = @"C:\Users\Public\Documents\UnityMeshVPN";
        private const string TokenPath = BaseDir + @"\auth.token";
        private const string UiSettingsPath = BaseDir + @"\ui-settings.json";
        private const string StateJsonPath = BaseDir + @"\state.json";
        private const string XrayConfigPath = BaseDir + @"\xray.json";
        private const string InstallAdminPath = BaseDir + @"\install-admin.ps1";
        private const string VersionFilePath = BaseDir + @"\version.txt";
        private const string UpdaterPs1Path = BaseDir + @"\update-from-github.ps1";
        private const string UninstallCmdPath = BaseDir + @"\Uninstall-UnityMeshVPN.cmd";
        private const string LogsDir = BaseDir + @"\logs";
        private const string ExePath = BaseDir + @"\UnityMeshVPN.exe";
        private const string AppIcoPath = BaseDir + @"\app.ico";
        private const string ApiBase = "http://127.0.0.1:10810";
        private const string RunRegSubkey = @"Software\Microsoft\Windows\CurrentVersion\Run";
        private const string StartupApprovedRunSubkey = @"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
        private const string RunRegName = "UnityMeshVPN";
        private const string ShowEventName = @"Local\UnityMeshVPN_GUI_ShowEvent";

        [DllImport("user32.dll", SetLastError = true)]
        private static extern bool DestroyIcon(IntPtr hIcon);

        [DllImport("user32.dll")]
        private static extern bool SetForegroundWindow(IntPtr hWnd);

        [DllImport("user32.dll")]
        private static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);

        [DllImport("user32.dll")]
        private static extern bool IsIconic(IntPtr hWnd);

        [DllImport("user32.dll", SetLastError = true)]
        private static extern bool RegisterHotKey(IntPtr hWnd, int id, uint fsModifiers, uint vk);

        [DllImport("user32.dll", SetLastError = true)]
        private static extern bool UnregisterHotKey(IntPtr hWnd, int id);

        [DllImport("user32.dll", SetLastError = true)]
        private static extern bool OpenClipboard(IntPtr hWndNewOwner);

        [DllImport("user32.dll", SetLastError = true)]
        private static extern bool CloseClipboard();

        [DllImport("user32.dll", SetLastError = true)]
        private static extern bool EmptyClipboard();

        [DllImport("user32.dll", SetLastError = true)]
        private static extern IntPtr SetClipboardData(uint uFormat, IntPtr hMem);

        [DllImport("user32.dll", CharSet = CharSet.Auto)]
        private static extern IntPtr SendMessage(IntPtr hWnd, uint Msg, IntPtr wParam, IntPtr lParam);

        [DllImport("shell32.dll")]
        private static extern void SHChangeNotify(int wEventId, uint uFlags, IntPtr dwItem1, IntPtr dwItem2);

        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern IntPtr GlobalAlloc(uint uFlags, UIntPtr dwBytes);

        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern IntPtr GlobalLock(IntPtr hMem);

        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern bool GlobalUnlock(IntPtr hMem);

        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern IntPtr GlobalFree(IntPtr hMem);

        private const uint CF_UNICODETEXT = 13;
        private const uint GMEM_MOVEABLE = 0x0002;

        private const int SW_RESTORE = 9;
        private const int HOTKEY_TOGGLE_ID = 0x554D;
        private const uint MOD_ALT = 0x0001;
        private const uint MOD_CONTROL = 0x0002;
        private const uint MOD_NOREPEAT = 0x4000;
        private const uint VK_V = 0x56;
        private const int WM_HOTKEY = 0x0312;
        private const uint WM_SETICON = 0x0080;
        private const int ICON_SMALL = 0;
        private const int ICON_BIG = 1;
        private const int SHCNE_ASSOCCHANGED = 0x08000000;
        private const uint SHCNF_IDLIST = 0x0000;
        private const int PollVisibleMs = 3000;
        private const int PollHiddenMs = 20000;

        private static readonly Dictionary<string, WpfBrush> _brushCache = new Dictionary<string, WpfBrush>(StringComparer.OrdinalIgnoreCase);
        private static readonly object _brushLock = new object();
        private static ControlTemplate _dialogCloseBtnTemplate;
        private static CubicEase _cubicEaseOut;
        private static QuinticEase _quinticEaseOut;
        private static ControlTemplate _animatedMenuTemplateDown;
        private static ControlTemplate _animatedMenuTemplateUp;
        private static ControlTemplate _animatedMenuItemTemplate;

        private ControlTemplate _switchTemplate;
        private ControlTemplate _flatBtnTemplate;
        private ControlTemplate _tabBtnTemplate;
        private ControlTemplate _iconBtnTemplate;

        private Border _rootCard;
        private ScaleTransform _rootScale;
        private TranslateTransform _rootTranslate;
        private System.Windows.Shapes.Line _titleMeshActiveSpoke;
        private Ellipse _titleMeshCenterNode;
        private Ellipse _titleMeshTopNode;

        private Canvas _mapCanvas;
        private Canvas _mapWorldLayer;
        private ScaleTransform _mapWorldScale;
        private TranslateTransform _mapWorldTranslate;
        private WpfPath _mapGridPath;
        private WpfPath _mapLandPath;
        private WpfPath _mapSeaCutoutPath;
        private WpfPath _mapArcGlowPath;
        private WpfPath _mapArcPath;
        private WpfPath _mapArcHeadPath;
        private Ellipse _mapArcTipHalo;
        private Ellipse _mapArcTipDot;
        private Ellipse _mapOriginRipple;
        private Ellipse _mapOriginRipple2;
        private Ellipse _mapDestRipple;
        private Ellipse _mapDestRipple2;
        private Ellipse _mapOriginHalo;
        private Ellipse _mapOriginDot;
        private Ellipse _mapDestHalo;
        private Ellipse _mapDestDot;
        private TextBlock _mapOriginLabel;
        private TextBlock _mapDestLabel;
        private TextBlock _mapRouteHeader;
        private TextBlock _mapOriginIpText;
        private SolidColorBrush _mapArcBrush;
        private SolidColorBrush _mapArcGlowBrush;
        private SolidColorBrush _mapArcHeadBrush;
        private SolidColorBrush _mapArcTipCoreBrush;
        private RadialGradientBrush _mapTipGlowSage;
        private RadialGradientBrush _mapTipGlowSand;
        private RadialGradientBrush _mapTipGlowAsh;
        private TranslateTransform _txArcTipHalo;
        private ScaleTransform _scArcTipHalo;
        private TranslateTransform _txArcTipDot;
        private ScaleTransform _scArcTipDot;
        private TranslateTransform _txOriginRipple1;
        private ScaleTransform _scOriginRipple1;
        private TranslateTransform _txOriginRipple2;
        private ScaleTransform _scOriginRipple2;
        private TranslateTransform _txDestRipple1;
        private ScaleTransform _scDestRipple1;
        private TranslateTransform _txDestRipple2;
        private ScaleTransform _scDestRipple2;
        private TranslateTransform _txOriginHalo;
        private ScaleTransform _scOriginHalo;
        private TranslateTransform _txOriginDot;
        private TranslateTransform _txDestHalo;
        private ScaleTransform _scDestHalo;
        private TranslateTransform _txDestDot;
        private ScaleTransform _scDestDot;
        private TranslateTransform _txOriginLabel;
        private TranslateTransform _txDestLabel;
        private string _cachedOriginLabelText = "";
        private double _cachedOriginLabelW = 72.0;
        private string _cachedDestLabelText = "";
        private double _cachedDestLabelW = 60.0;
        private Border _powerRingBorder;
        private SolidColorBrush _powerRingBgBrush;
        private SolidColorBrush _powerRingBorderBrush;
        private SolidColorBrush _powerIconBrush;
        private Canvas _powerOrbitCanvas;
        private RotateTransform _powerOrbitRotate;
        private SolidColorBrush _powerOrbitBrush;
        private Ellipse _powerPulseRing;
        private ScaleTransform _powerPulseScale;
        private SolidColorBrush _powerPulseBrush;
        private ScaleTransform _powerBtnScale;
        private WpfButton _homeChannelBtn;
        private TextBlock _homeChannelBtnText;

        private string _originIp = "";
        private string _originCity = "Определяем...";
        private double _originLat = 55.7558;
        private double _originLon = 37.6173;
        private bool _hasOriginGeo;
        private string _destCity = "Хельсинки";
        private double _destLat = 60.1699;
        private double _destLon = 24.9384;
        private sealed class DestGeoEntry
        {
            public string City;
            public double Lat;
            public double Lon;
            public long SavedTicks;
            public bool IsFallback;
        }

        private const double MapWorldWidth = 1440.0;
        private static readonly double MapWorldMinMercY = MercatorY(-62.0);
        private static readonly double MapWorldMaxMercY = MercatorY(80.0);
        private static readonly double MapWorldHeight = MapWorldWidth * (MapWorldMaxMercY - MapWorldMinMercY) / (2.0 * Math.PI);

        private string _resolvedDestKey = "";
        private string _pendingDestKey = "";
        private volatile bool _destGeoInFlight;
        private readonly Dictionary<string, DestGeoEntry> _destGeoCache = new Dictionary<string, DestGeoEntry>(StringComparer.Ordinal);
        private volatile bool _geoInFlight;
        private long _lastGeoSuccessTicks;
        private string _mapVisualMode = "off";
        private bool _mapCanonicalBuilt;
        private string _dispDestCity = "Хельсинки";
        private double _dispDestLat = 60.1699;
        private double _dispDestLon = 24.9384;
        private bool _camInitialized;
        private double _camCx;
        private double _camCy;
        private double _camLogScale;
        private double _camFromCx;
        private double _camFromCy;
        private double _camFromLogScale;
        private double _camToCx;
        private double _camToCy;
        private double _camToLogScale;
        private bool _mapSwitchActive;
        private bool _mapRetractHoldAtOrigin;
        private bool _mapSwitchLaunchOnly;
        private bool _mapSwitchSwapped;
        private bool _mapSwitchLockRippleFired;
        private bool _switchRequestedByAction;
        private bool _modalDialogOpen;
        private bool _queuedSwitchPending;
        private double _queuedDestLat;
        private double _queuedDestLon;
        private string _queuedDestCity = "";
        private long _mapSwitchStartStamp;
        private double _mapSwitchDurationMs = 1340.0;
        private double _mapSwitchFromArc = 1.0;
        private double _swFromCx;
        private double _swFromCy;
        private double _swFromLogScale;
        private double _swMidCx;
        private double _swMidCy;
        private double _swMidLogScale;
        private double _swToCx;
        private double _swToCy;
        private double _swToLogScale;
        private double _ovW;
        private double _ovH;
        private double _mapCameraZoom;
        private double _mapArcProgress;
        private double _mapAnimFromZoom;
        private double _mapAnimToZoom;
        private double _mapAnimFromArc;
        private double _mapAnimToArc;
        private long _mapAnimStartStamp;
        private double _mapAnimDurationMs = 1060.0;
        private bool _mapAnimExpanding = true;
        private bool _mapTargetShowRoute;
        private bool _mapInitialSynced;
        private bool _mapAnimActive;
        private bool _mapRippleActive;
        private bool _mapRippleOnDest = true;
        private double _mapRippleProgress = 1.0;
        private long _mapRippleStartStamp;
        private double _mapRippleDurationMs = 740.0;
        private bool _mapColorBlendActive;
        private WpfColor _mapColorCurrent = ColorFromHex("#78808A");
        private WpfColor _mapColorFrom = ColorFromHex("#78808A");
        private WpfColor _mapColorTo = ColorFromHex("#78808A");
        private long _mapColorBlendStartStamp;
        private double _mapColorBlendDurationMs = 420.0;
        private bool _mapConnectingPulseActive;
        private long _mapPulseStartStamp;
        private double _mapPulseHeadU = -1.0;
        private bool _powerOrbitActive;
        private double _powerOrbitOpacity;
        private double _powerOrbitAngle;
        private long _powerOrbitLastStamp;
        private bool _powerPulseActive;
        private long _powerPulseStartStamp;
        private double _powerPulseDurationMs = 560.0;
        private bool _powerDetentActive;
        private long _powerDetentStartStamp;
        private bool _mapRenderingHooked;

        private bool _tabSlideActive;
        private long _tabSlideStartStamp;
        private double _tabSlideDurationMs = 330.0;
        private int _tabSlideFromIdx = -1;
        private int _tabSlideToIdx;
        private double _tabSlideDir = 1.0;
        private bool _tabPillSpringActive;
        private double _tabPillX;
        private double _tabPillVel;
        private double _tabPillTargetX;
        private bool _tabTextBlendActive;
        private long _tabTextBlendStartStamp;
        private long _uiAnimLastStamp;
        private double _tabColWidth = 120.0;

        private Grid _popoverLayer;
        private Border _popoverBackdrop;
        private Canvas _popoverCanvas;
        private Border _popoverCard;
        private ScaleTransform _popoverScale;
        private TranslateTransform _popoverTranslate;
        private Grid _popoverContentGrid;
        private Border _popoverHoverPill;
        private TranslateTransform _popoverPillTranslate;
        private StackPanel _popoverItemsHost;
        private bool _popoverVisible;
        private bool _popoverAnimatingOpen;
        private bool _popoverAnimActive;
        private long _popoverAnimStartStamp;
        private bool _popoverOpensUpward;
        private bool _popoverHoverPillSpringActive;
        private bool _popoverHoverPillVisible;
        private double _popoverPillY;
        private double _popoverPillVel;
        private double _popoverPillTargetY;
        private double _popoverPillOpacity;

        private Border _updateProgFill;
        private ScaleTransform _updateProgFillScale;
        private TextBlock _updateProgressPctText;
        private TranslateTransform _updateCardTranslate;
        private bool _updateProgAnimActive;
        private double _updateProgCurrent;
        private double _updateProgTarget;

        private Grid _tabGrid;
        private Grid _tabPillHost;
        private Border _tabIndicator;
        private TranslateTransform _tabIndicatorTranslate;
        private ScaleTransform _tabIndicatorScale;
        private WpfButton _tabHomeBtn;
        private TextBlock _tabHomeText;
        private SolidColorBrush _tabHomeTextBrush;
        private WpfButton _tabAppsBtn;
        private TextBlock _tabAppsText;
        private SolidColorBrush _tabAppsTextBrush;
        private WpfButton _tabSettingsBtn;
        private TextBlock _tabSettingsText;
        private SolidColorBrush _tabSettingsTextBrush;
        private UIElement _tabHomePanel;
        private UIElement _tabAppsPanel;
        private UIElement _tabSettingsPanel;
        private TranslateTransform _tabHomeTranslate;
        private TranslateTransform _tabAppsTranslate;
        private TranslateTransform _tabSettingsTranslate;
        private ScaleTransform _tabHomeScale;
        private ScaleTransform _tabAppsScale;
        private ScaleTransform _tabSettingsScale;
        private int _activeTabIndex;
        private int _tabAnimToken;

        private Ellipse _heroStatusDot;
        private SolidColorBrush _heroStatusDotBrush;
        private Border _pingPill;
        private WpfButton _powerButton;
        private WpfPath _powerIconPath;
        private TextBlock _statusTitle;
        private TextBlock _statusSub;
        private TextBlock _uptimeText;
        private TextBlock _pingText;
        private TextBlock _trafficSpeedText;
        private TextBlock _trafficTotalText;

        private Border _daemonBanner;
        private WpfButton _startSvcBtn;
        private Border _updateProgressCard;
        private TextBlock _updateProgressText;
        private Grid _rootGrid;

        private Border _gamesBadge;
        private TextBlock _gamesBadgeText;
        private TextBlock _gamesLbl;
        private TextBlock _appsCountText;
        private WpfButton _rescanBrowsersBtn;
        private WpfButton _addAppBtn;
        private StackPanel _appsListStack;
        private TextBlock _diagText;

        private WpfButton _domainsBtn;
        private TextBlock _domainsBtnText;
        private WpfButton _subsBtn;
        private TextBlock _subsBtnText;
        private List<SubscriptionItem> _cachedSubs = new List<SubscriptionItem>();
        private WpfCheckBox _swFullVpn;
        private WpfCheckBox _swBypassRu;
        private WpfCheckBox _swAiProxy;
        private WpfCheckBox _swAutostart;
        private WpfCheckBox _swMinToTray;
        private WpfCheckBox _swHotkey;

        private WpfButton _diagBtn;
        private WpfButton _reconnectBtn;
        private WpfButton _leakCheckBtn;
        private WpfButton _geodataBtn;
        private WpfButton _copyProxyBtn;
        private WpfButton _copyReportBtn;
        private WpfButton _logsBtn;
        private WpfButton _updateBtn;
        private WpfButton _repairBtn;
        private WpfButton _uninstallBtn;

        private WinForms.NotifyIcon _trayIcon;
        private WinForms.ToolStripMenuItem _trayToggleItem;
        private WinForms.ToolStripMenuItem _trayReconnectItem;
        private WinForms.ToolStripMenuItem _trayChannelMenu;
        private WinForms.ToolStripMenuItem _trayFullVpnItem;
        private WinForms.ToolStripMenuItem _trayBypassRuItem;
        private Dictionary<string, WinForms.ToolStripMenuItem> _trayChannelItems = new Dictionary<string, WinForms.ToolStripMenuItem>();
        private Dictionary<string, int> _profilePings = new Dictionary<string, int>();
        private volatile bool _probingProfiles;
        private System.Drawing.Icon _icoOn;
        private System.Drawing.Icon _icoOff;
        private System.Drawing.Icon _icoWarn;
        private System.Drawing.Icon _winIconBig;
        private System.Drawing.Icon _winIconSmall;
        private System.Drawing.Font _trayMenuFont;
        private System.Drawing.Font _trayOpenItemFont;
        private System.Drawing.Font _trayDropDownFont;
        private ScrollViewer _popoverScroll;
        private IntPtr _hIcoOn = IntPtr.Zero;
        private IntPtr _hIcoOff = IntPtr.Zero;
        private IntPtr _hIcoWarn = IntPtr.Zero;

        private DispatcherTimer _pollTimer;
        private DispatcherTimer _bgUpdateTimer;
        private Border _verBadge;
        private TextBlock _verBadgeText;
        private string _availableUpdateVer = "";
        private EventWaitHandle _showEvent;
        private volatile bool _allowClose;
        private volatile bool _exiting;
        private volatile bool _actionInFlight;
        private volatile bool _autostartInFlight;
        private volatile bool _fullVpnInFlight;
        private volatile bool _bypassRuInFlight;
        private volatile bool _aiProxyInFlight;
        private volatile bool _pollInFlight;
        private volatile bool _subsRefreshInFlight;
        private int _statusEpoch = 0;
        private int _consecutiveOfflinePolls;
        private bool _updatingUi;
        private bool _autoSyncTriggered;
        private bool _minimizeToTray = true;
        private bool _hotkeyEnabled = true;
        private bool _hotkeyRegistered;
        private IntPtr _hotkeyHwnd = IntPtr.Zero;
        private HwndSource _hwndSource;
        private bool _hasPrevTrafficSample;
        private long _prevDownBytes;
        private long _prevUpBytes;
        private long _prevTrafficSampleTicks;
        private bool _cachedRegAutostart;
        private string _vpnServerHost = "77.232.143.169";
        private int _vpnServerPort = 443;
        private string _nodeLabel = "FI-Laptop";
        private string _appVersion = "";
        private volatile bool _updateCheckInFlight;
        private volatile bool _silentUpdateInFlight;
        private string _lastHeroVisualState = "";
        private string _lastHeroSub = "";
        private string _lastTrayMode = "";
        private string _lastTrayTooltip = "";
        private string _lastAppsSig = "";
        private static string _cachedToken = "";
        private DaemonStatus _lastStatus;
        private int _diagSeq;
        private long _lastUpdaterLaunchTicks;
        private volatile bool _diagDialogInFlight;

        public MainWindow(bool startMinimized, EventWaitHandle showEvent)
        {
            _showEvent = showEvent;
            _lastStatus = new DaemonStatus();

            LoadNodeInfoFromXrayConfig();
            LoadLocalVersion();
            LoadUiSettings();
            BuildWindow();
            InitTrayIcon();
            InitializeGlobalHotkey();
            StartShowListener();

            if (startMinimized)
            {
                this.ShowInTaskbar = false;
                this.Visibility = Visibility.Hidden;
            }

            StartPolling(startMinimized);
            StartBackgroundUpdateChecks();
            RefreshOriginGeoAsync(false);
            SyncShortcutIconsAsync();
        }

        public static WpfBrush BrushFromHex(string hex)
        {
            lock (_brushLock)
            {
                WpfBrush cached;
                if (_brushCache.TryGetValue(hex, out cached))
                {
                    return cached;
                }
                WpfColor c = (WpfColor)System.Windows.Media.ColorConverter.ConvertFromString(hex);
                SolidColorBrush b = new SolidColorBrush(c);
                b.Freeze();
                _brushCache[hex] = b;
                return b;
            }
        }

        private static WpfColor ColorFromHex(string hex)
        {
            return (WpfColor)System.Windows.Media.ColorConverter.ConvertFromString(hex);
        }

        public static CubicEase CreateCubicEase()
        {
            if (_cubicEaseOut == null)
            {
                CubicEase ease = new CubicEase();
                ease.EasingMode = EasingMode.EaseOut;
                ease.Freeze();
                _cubicEaseOut = ease;
            }
            return _cubicEaseOut;
        }

        public static QuinticEase CreateQuinticEase()
        {
            if (_quinticEaseOut == null)
            {
                QuinticEase ease = new QuinticEase();
                ease.EasingMode = EasingMode.EaseOut;
                ease.Freeze();
                _quinticEaseOut = ease;
            }
            return _quinticEaseOut;
        }

        private static ControlTemplate GetAnimatedMenuItemTemplate()
        {
            if (_animatedMenuItemTemplate == null)
            {
                string miXaml =
                    "<ControlTemplate xmlns=\"http://schemas.microsoft.com/winfx/2006/xaml/presentation\" xmlns:x=\"http://schemas.microsoft.com/winfx/2006/xaml\" TargetType=\"MenuItem\">" +
                    "<Grid SnapsToDevicePixels=\"True\">" +
                    "<Border x:Name=\"hi\" CornerRadius=\"8\" Background=\"#282D36\" Opacity=\"0\" IsHitTestVisible=\"False\"/>" +
                    "<Border Background=\"Transparent\" Padding=\"10,7,12,7\">" +
                    "<ContentPresenter x:Name=\"cp\" ContentSource=\"Header\" VerticalAlignment=\"Center\">" +
                    "<ContentPresenter.RenderTransform><TranslateTransform x:Name=\"cpTx\" X=\"0\"/></ContentPresenter.RenderTransform>" +
                    "</ContentPresenter>" +
                    "</Border>" +
                    "</Grid>" +
                    "<ControlTemplate.Triggers>" +
                    "<Trigger Property=\"IsHighlighted\" Value=\"True\">" +
                    "<Trigger.EnterActions><BeginStoryboard><Storyboard>" +
                    "<DoubleAnimation Storyboard.TargetName=\"hi\" Storyboard.TargetProperty=\"Opacity\" To=\"1\" Duration=\"0:0:0.11\"/>" +
                    "<DoubleAnimation Storyboard.TargetName=\"cpTx\" Storyboard.TargetProperty=\"X\" To=\"2.5\" Duration=\"0:0:0.14\" DecelerationRatio=\"0.8\"/>" +
                    "</Storyboard></BeginStoryboard></Trigger.EnterActions>" +
                    "<Trigger.ExitActions><BeginStoryboard><Storyboard>" +
                    "<DoubleAnimation Storyboard.TargetName=\"hi\" Storyboard.TargetProperty=\"Opacity\" To=\"0\" Duration=\"0:0:0.14\"/>" +
                    "<DoubleAnimation Storyboard.TargetName=\"cpTx\" Storyboard.TargetProperty=\"X\" To=\"0\" Duration=\"0:0:0.14\" DecelerationRatio=\"0.8\"/>" +
                    "</Storyboard></BeginStoryboard></Trigger.ExitActions>" +
                    "</Trigger>" +
                    "<Trigger Property=\"IsEnabled\" Value=\"False\"><Setter Property=\"Opacity\" Value=\"0.48\"/></Trigger>" +
                    "</ControlTemplate.Triggers></ControlTemplate>";
                _animatedMenuItemTemplate = (ControlTemplate)XamlReader.Parse(miXaml);
            }
            return _animatedMenuItemTemplate;
        }

        private static System.Windows.Controls.ContextMenu BuildAnimatedContextMenu(bool opensUpward)
        {
            System.Windows.Controls.ContextMenu cm = new System.Windows.Controls.ContextMenu();
            cm.Background = WpfBrushes.Transparent;
            cm.BorderThickness = new Thickness(0);
            cm.HasDropShadow = false;
            try
            {
                ControlTemplate tmpl = opensUpward ? _animatedMenuTemplateUp : _animatedMenuTemplateDown;
                if (tmpl == null)
                {
                    string originStr = opensUpward ? "0.5,1" : "0.5,0";
                    string cmXaml =
                        "<ControlTemplate xmlns=\"http://schemas.microsoft.com/winfx/2006/xaml/presentation\" xmlns:x=\"http://schemas.microsoft.com/winfx/2006/xaml\" TargetType=\"ContextMenu\">" +
                        "<Border x:Name=\"menuCard\" CornerRadius=\"12\" Background=\"#1C1F24\" BorderBrush=\"#2E333B\" BorderThickness=\"1\" Padding=\"4\" SnapsToDevicePixels=\"True\" RenderTransformOrigin=\"" + originStr + "\">" +
                        "<Border.RenderTransform><TransformGroup><ScaleTransform x:Name=\"mcScale\" ScaleX=\"1\" ScaleY=\"1\"/><TranslateTransform x:Name=\"mcTx\" X=\"0\" Y=\"0\"/></TransformGroup></Border.RenderTransform>" +
                        "<StackPanel IsItemsHost=\"True\" KeyboardNavigation.DirectionalNavigation=\"Cycle\"/>" +
                        "</Border></ControlTemplate>";
                    tmpl = (ControlTemplate)XamlReader.Parse(cmXaml);
                    if (opensUpward) _animatedMenuTemplateUp = tmpl;
                    else _animatedMenuTemplateDown = tmpl;
                }
                cm.Template = tmpl;
            }
            catch { }

            cm.Opened += delegate
            {
                try
                {
                    if (cm.Template == null) return;
                    QuinticEase ease = CreateQuinticEase();
                    Duration scaleDur = new Duration(TimeSpan.FromMilliseconds(220));
                    Duration fadeDur = new Duration(TimeSpan.FromMilliseconds(150));

                    Border card = cm.Template.FindName("menuCard", cm) as Border;
                    if (card != null)
                    {
                        DoubleAnimation opAnim = new DoubleAnimation(0.0, 1.0, fadeDur);
                        opAnim.EasingFunction = ease;
                        card.BeginAnimation(UIElement.OpacityProperty, opAnim);
                    }
                    ScaleTransform sc = cm.Template.FindName("mcScale", cm) as ScaleTransform;
                    if (sc != null)
                    {
                        DoubleAnimation sx = new DoubleAnimation(0.94, 1.0, scaleDur);
                        DoubleAnimation sy = new DoubleAnimation(0.88, 1.0, scaleDur);
                        sx.EasingFunction = ease;
                        sy.EasingFunction = ease;
                        sc.BeginAnimation(ScaleTransform.ScaleXProperty, sx);
                        sc.BeginAnimation(ScaleTransform.ScaleYProperty, sy);
                    }
                    TranslateTransform tx = cm.Template.FindName("mcTx", cm) as TranslateTransform;
                    if (tx != null)
                    {
                        double fromY = opensUpward ? 10.0 : -10.0;
                        DoubleAnimation ty = new DoubleAnimation(fromY, 0.0, scaleDur);
                        ty.EasingFunction = ease;
                        tx.BeginAnimation(TranslateTransform.YProperty, ty);
                    }

                    int visIdx = 0;
                    double itemFromY = opensUpward ? 5.0 : -5.0;
                    for (int idx = 0; idx < cm.Items.Count; idx++)
                    {
                        System.Windows.Controls.MenuItem mi = cm.Items[idx] as System.Windows.Controls.MenuItem;
                        if (mi == null) continue;
                        TranslateTransform itx = mi.RenderTransform as TranslateTransform;
                        if (itx == null)
                        {
                            itx = new TranslateTransform(0.0, 0.0);
                            mi.RenderTransform = itx;
                        }
                        if (visIdx < 9)
                        {
                            TimeSpan delay = TimeSpan.FromMilliseconds(visIdx * 16);
                            DoubleAnimation iOp = new DoubleAnimation(0.15, 1.0, new Duration(TimeSpan.FromMilliseconds(180)));
                            iOp.BeginTime = delay;
                            iOp.EasingFunction = ease;
                            mi.BeginAnimation(UIElement.OpacityProperty, iOp);

                            DoubleAnimation iTy = new DoubleAnimation(itemFromY, 0.0, new Duration(TimeSpan.FromMilliseconds(190)));
                            iTy.BeginTime = delay;
                            iTy.EasingFunction = ease;
                            itx.BeginAnimation(TranslateTransform.YProperty, iTy);
                        }
                        visIdx++;
                    }
                }
                catch { }
            };

            return cm;
        }

        public static WpfBrush CreateFrozenVerticalGradient(string topHex, string bottomHex)
        {
            string key = "vgrad:" + topHex + ":" + bottomHex;
            lock (_brushLock)
            {
                WpfBrush cached;
                if (_brushCache.TryGetValue(key, out cached))
                {
                    return cached;
                }
                LinearGradientBrush lg = new LinearGradientBrush();
                lg.StartPoint = new System.Windows.Point(0.2, 0.0);
                lg.EndPoint = new System.Windows.Point(0.8, 1.0);
                lg.GradientStops.Add(new GradientStop(ColorFromHex(topHex), 0.0));
                lg.GradientStops.Add(new GradientStop(ColorFromHex(bottomHex), 1.0));
                lg.Freeze();
                _brushCache[key] = lg;
                return lg;
            }
        }

        public static Border CreateGlassCardBorder(double cornerRadius, Thickness padding)
        {
            Border card = new Border();
            card.Background = BrushFromHex("#202327");
            card.BorderBrush = BrushFromHex("#282B30");
            card.BorderThickness = new Thickness(1);
            card.CornerRadius = new CornerRadius(cornerRadius);
            card.Padding = padding;
            card.SnapsToDevicePixels = true;
            return card;
        }

        private static Style _matteScrollStyleCache;

        public static Style CreateMatteScrollBarStyle()
        {
            if (_matteScrollStyleCache != null) return _matteScrollStyleCache;
            try
            {
                string xaml =
                    "<Style xmlns=\"http://schemas.microsoft.com/winfx/2006/xaml/presentation\" xmlns:x=\"http://schemas.microsoft.com/winfx/2006/xaml\" TargetType=\"ScrollBar\">" +
                    "<Setter Property=\"Stylus.IsFlicksEnabled\" Value=\"False\"/>" +
                    "<Setter Property=\"Background\" Value=\"Transparent\"/>" +
                    "<Setter Property=\"Width\" Value=\"6\"/>" +
                    "<Setter Property=\"MinWidth\" Value=\"6\"/>" +
                    "<Setter Property=\"Template\">" +
                    "<Setter.Value>" +
                    "<ControlTemplate TargetType=\"ScrollBar\">" +
                    "<Grid Background=\"Transparent\" SnapsToDevicePixels=\"True\">" +
                    "<Track x:Name=\"PART_Track\" IsDirectionReversed=\"True\">" +
                    "<Track.DecreaseRepeatButton><RepeatButton Command=\"ScrollBar.LineUpCommand\" Opacity=\"0\" Focusable=\"False\"/></Track.DecreaseRepeatButton>" +
                    "<Track.IncreaseRepeatButton><RepeatButton Command=\"ScrollBar.LineDownCommand\" Opacity=\"0\" Focusable=\"False\"/></Track.IncreaseRepeatButton>" +
                    "<Track.Thumb><Thumb><Thumb.Template><ControlTemplate TargetType=\"Thumb\">" +
                    "<Border x:Name=\"tb\" CornerRadius=\"3\" Background=\"#353B45\" Margin=\"0,2,0,2\"/>" +
                    "<ControlTemplate.Triggers>" +
                    "<Trigger Property=\"IsMouseOver\" Value=\"True\"><Setter TargetName=\"tb\" Property=\"Background\" Value=\"#4C5564\"/></Trigger>" +
                    "<Trigger Property=\"IsDragging\" Value=\"True\"><Setter TargetName=\"tb\" Property=\"Background\" Value=\"#7C9E89\"/></Trigger>" +
                    "</ControlTemplate.Triggers></ControlTemplate></Thumb.Template></Thumb></Track.Thumb>" +
                    "</Track></Grid></ControlTemplate></Setter.Value></Setter>" +
                    "<Style.Triggers><Trigger Property=\"Orientation\" Value=\"Horizontal\">" +
                    "<Setter Property=\"Width\" Value=\"Auto\"/><Setter Property=\"MinWidth\" Value=\"0\"/>" +
                    "<Setter Property=\"Height\" Value=\"6\"/><Setter Property=\"MinHeight\" Value=\"6\"/>" +
                    "<Setter Property=\"Template\"><Setter.Value><ControlTemplate TargetType=\"ScrollBar\">" +
                    "<Grid Background=\"Transparent\" SnapsToDevicePixels=\"True\">" +
                    "<Track x:Name=\"PART_Track\" IsDirectionReversed=\"False\">" +
                    "<Track.DecreaseRepeatButton><RepeatButton Command=\"ScrollBar.LineLeftCommand\" Opacity=\"0\" Focusable=\"False\"/></Track.DecreaseRepeatButton>" +
                    "<Track.IncreaseRepeatButton><RepeatButton Command=\"ScrollBar.LineRightCommand\" Opacity=\"0\" Focusable=\"False\"/></Track.IncreaseRepeatButton>" +
                    "<Track.Thumb><Thumb><Thumb.Template><ControlTemplate TargetType=\"Thumb\">" +
                    "<Border x:Name=\"tb\" CornerRadius=\"3\" Background=\"#353B45\" Margin=\"2,0,2,0\"/>" +
                    "<ControlTemplate.Triggers>" +
                    "<Trigger Property=\"IsMouseOver\" Value=\"True\"><Setter TargetName=\"tb\" Property=\"Background\" Value=\"#4C5564\"/></Trigger>" +
                    "<Trigger Property=\"IsDragging\" Value=\"True\"><Setter TargetName=\"tb\" Property=\"Background\" Value=\"#7C9E89\"/></Trigger>" +
                    "</ControlTemplate.Triggers></ControlTemplate></Thumb.Template></Thumb></Track.Thumb>" +
                    "</Track></Grid></ControlTemplate></Setter.Value></Setter>" +
                    "</Trigger></Style.Triggers></Style>";
                _matteScrollStyleCache = (Style)XamlReader.Parse(xaml);
            }
            catch { }
            return _matteScrollStyleCache;
        }

        public static void ApplyMatteScrollBarStyle(FrameworkElement target)
        {
            if (target == null) return;
            try
            {
                if (!target.Resources.Contains(typeof(ScrollBar)))
                {
                    Style st = CreateMatteScrollBarStyle();
                    if (st != null) target.Resources.Add(typeof(ScrollBar), st);
                }
            }
            catch { }
        }

        public static Border CreateNordicDialogCard(out StackPanel contentHost)
        {
            Border card = new Border();
            ApplyMatteScrollBarStyle(card);
            card.Background = BrushFromHex("#181A1D");
            card.BorderBrush = BrushFromHex("#2C3036");
            card.BorderThickness = new Thickness(1);
            card.CornerRadius = new CornerRadius(16);
            card.ClipToBounds = true;
            card.SnapsToDevicePixels = true;
            card.RenderTransformOrigin = new System.Windows.Point(0.5, 0.46);

            ScaleTransform dScale = new ScaleTransform(0.955, 0.955);
            TranslateTransform dTx = new TranslateTransform(0.0, 10.0);
            TransformGroup dGroup = new TransformGroup();
            dGroup.Children.Add(dScale);
            dGroup.Children.Add(dTx);
            card.RenderTransform = dGroup;
            card.Opacity = 0.0;

            card.Loaded += delegate
            {
                QuinticEase ease = CreateQuinticEase();
                Duration motionDur = new Duration(TimeSpan.FromMilliseconds(240));
                Duration fadeDur = new Duration(TimeSpan.FromMilliseconds(180));

                DoubleAnimation opAnim = new DoubleAnimation(0.0, 1.0, fadeDur);
                opAnim.EasingFunction = ease;
                card.BeginAnimation(UIElement.OpacityProperty, opAnim);

                DoubleAnimation sxAnim = new DoubleAnimation(0.955, 1.0, motionDur);
                DoubleAnimation syAnim = new DoubleAnimation(0.955, 1.0, motionDur);
                DoubleAnimation tyAnim = new DoubleAnimation(10.0, 0.0, motionDur);
                sxAnim.EasingFunction = ease;
                syAnim.EasingFunction = ease;
                tyAnim.EasingFunction = ease;
                dScale.BeginAnimation(ScaleTransform.ScaleXProperty, sxAnim);
                dScale.BeginAnimation(ScaleTransform.ScaleYProperty, syAnim);
                dTx.BeginAnimation(TranslateTransform.YProperty, tyAnim);
            };

            contentHost = new StackPanel();
            card.Child = contentHost;
            return card;
        }

        public static WpfButton CreateDialogCloseButton()
        {
            if (_dialogCloseBtnTemplate == null)
            {
                string xaml =
                    "<ControlTemplate xmlns=\"http://schemas.microsoft.com/winfx/2006/xaml/presentation\" xmlns:x=\"http://schemas.microsoft.com/winfx/2006/xaml\" TargetType=\"Button\">" +
                    "<Border x:Name=\"bd\" CornerRadius=\"8\" Background=\"Transparent\" Width=\"26\" Height=\"26\" RenderTransformOrigin=\"0.5,0.5\" SnapsToDevicePixels=\"True\">" +
                    "<Border.RenderTransform><ScaleTransform x:Name=\"bdScale\" ScaleX=\"1\" ScaleY=\"1\"/></Border.RenderTransform>" +
                    "<Grid>" +
                    "<Border x:Name=\"hoverBg\" CornerRadius=\"8\" Background=\"#272B31\" Opacity=\"0\" IsHitTestVisible=\"False\"/>" +
                    "<ContentPresenter HorizontalAlignment=\"Center\" VerticalAlignment=\"Center\"/>" +
                    "</Grid>" +
                    "</Border>" +
                    "<ControlTemplate.Triggers>" +
                    "<Trigger Property=\"IsMouseOver\" Value=\"True\">" +
                    "<Trigger.EnterActions><BeginStoryboard><Storyboard><DoubleAnimation Storyboard.TargetName=\"hoverBg\" Storyboard.TargetProperty=\"Opacity\" To=\"1\" Duration=\"0:0:0.11\"/></Storyboard></BeginStoryboard></Trigger.EnterActions>" +
                    "<Trigger.ExitActions><BeginStoryboard><Storyboard><DoubleAnimation Storyboard.TargetName=\"hoverBg\" Storyboard.TargetProperty=\"Opacity\" To=\"0\" Duration=\"0:0:0.14\"/></Storyboard></BeginStoryboard></Trigger.ExitActions>" +
                    "</Trigger>" +
                    "<Trigger Property=\"IsPressed\" Value=\"True\">" +
                    "<Trigger.EnterActions><BeginStoryboard><Storyboard>" +
                    "<DoubleAnimation Storyboard.TargetName=\"bdScale\" Storyboard.TargetProperty=\"ScaleX\" To=\"0.92\" Duration=\"0:0:0.07\"/>" +
                    "<DoubleAnimation Storyboard.TargetName=\"bdScale\" Storyboard.TargetProperty=\"ScaleY\" To=\"0.92\" Duration=\"0:0:0.07\"/>" +
                    "</Storyboard></BeginStoryboard></Trigger.EnterActions>" +
                    "<Trigger.ExitActions><BeginStoryboard><Storyboard>" +
                    "<DoubleAnimation Storyboard.TargetName=\"bdScale\" Storyboard.TargetProperty=\"ScaleX\" To=\"1.0\" Duration=\"0:0:0.13\"/>" +
                    "<DoubleAnimation Storyboard.TargetName=\"bdScale\" Storyboard.TargetProperty=\"ScaleY\" To=\"1.0\" Duration=\"0:0:0.13\"/>" +
                    "</Storyboard></BeginStoryboard></Trigger.ExitActions>" +
                    "</Trigger>" +
                    "</ControlTemplate.Triggers></ControlTemplate>";
                _dialogCloseBtnTemplate = (ControlTemplate)XamlReader.Parse(xaml);
            }
            WpfButton xBtn = new WpfButton();
            xBtn.Template = _dialogCloseBtnTemplate;
            xBtn.Content = new TextBlock { Text = "\u2715", Foreground = BrushFromHex("#8E9299"), FontSize = 11.5 };
            xBtn.Cursor = System.Windows.Input.Cursors.Hand;
            return xBtn;
        }

        private static readonly double[][,] _coastLandRings = new double[][,]
        {
            // 1. Full Eurasia mainland (Western Europe, Scandinavia, Siberia, East Asia, Indochina, India, Arabia, Mediterranean)
            new double[,]
            {
                { 43.5, -5.0 }, { 45.5, -1.2 }, { 48.4, -4.5 }, { 50.0, 1.5 }, { 51.2, 3.0 }, { 53.2, 4.9 }, { 53.6, 8.6 },
                { 55.5, 8.1 }, { 57.1, 8.6 }, { 57.7, 10.6 }, { 56.1, 10.3 }, { 55.4, 9.7 }, { 54.4, 10.2 },
                { 54.0, 11.0 }, { 54.4, 13.7 }, { 53.9, 14.3 }, { 54.8, 18.4 }, { 54.4, 19.7 }, { 55.0, 20.5 }, { 55.7, 21.1 },
                { 57.6, 21.7 }, { 57.0, 24.1 }, { 57.9, 24.4 }, { 59.4, 24.7 }, { 59.4, 28.0 }, { 59.95, 30.2 },
                { 60.5, 28.0 }, { 60.2, 24.94 }, { 60.0, 22.8 }, { 60.5, 21.3 }, { 62.5, 21.2 }, { 63.8, 22.8 }, { 65.0, 25.4 },
                { 65.8, 24.2 }, { 65.6, 22.2 }, { 63.8, 20.3 }, { 62.4, 17.4 }, { 60.7, 17.2 }, { 59.3, 18.4 }, { 57.7, 16.7 },
                { 56.2, 15.6 }, { 55.4, 14.2 }, { 55.6, 12.9 }, { 56.1, 12.6 }, { 57.7, 11.8 }, { 59.1, 10.7 }, { 58.0, 7.5 },
                { 59.0, 5.6 }, { 60.4, 5.3 }, { 62.5, 6.2 }, { 64.0, 10.0 }, { 67.3, 14.4 }, { 69.6, 18.9 }, { 71.1, 25.8 },
                { 70.4, 31.1 }, { 69.1, 33.4 }, { 69.0, 36.5 }, { 67.2, 41.2 }, { 66.1, 38.0 }, { 66.7, 33.0 }, { 65.2, 34.7 },
                { 64.0, 38.0 }, { 64.7, 40.5 }, { 66.0, 39.8 }, { 67.9, 44.2 }, { 66.8, 44.5 }, { 67.6, 48.0 }, { 68.9, 53.0 },
                { 69.7, 60.5 }, { 72.8, 70.0 }, { 73.5, 85.0 }, { 77.5, 104.0 }, { 73.5, 125.0 }, { 71.0, 150.0 }, { 68.8, 172.0 },
                { 64.5, 172.0 }, { 60.0, 165.0 }, { 51.0, 156.7 }, { 61.5, 162.0 }, { 59.5, 143.0 }, { 54.0, 138.0 },
                { 43.0, 132.0 }, { 38.0, 128.5 }, { 35.1, 129.0 }, { 35.0, 126.5 }, { 39.5, 124.0 }, { 37.5, 122.0 },
                { 31.2, 121.9 }, { 23.0, 116.5 }, { 21.5, 108.5 }, { 16.0, 108.2 }, { 8.6, 105.0 }, { 13.5, 100.5 },
                { 1.3, 103.8 }, { 6.5, 100.0 }, { 16.5, 97.6 }, { 16.0, 94.3 }, { 22.3, 91.8 }, { 21.6, 89.0 },
                { 16.5, 82.2 }, { 13.0, 80.3 }, { 8.1, 77.5 }, { 15.4, 73.8 }, { 19.1, 72.8 }, { 21.5, 72.2 },
                { 20.7, 70.4 }, { 23.0, 68.9 }, { 24.8, 67.0 }, { 25.4, 57.5 }, { 27.1, 56.3 }, { 30.0, 48.5 },
                { 25.3, 51.5 }, { 25.2, 55.3 }, { 22.5, 59.8 }, { 17.0, 54.1 }, { 12.6, 43.5 }, { 21.5, 39.1 },
                { 29.5, 34.9 }, { 28.0, 33.7 }, { 31.2, 32.5 }, { 33.9, 35.5 }, { 36.8, 35.8 }, { 36.5, 34.0 },
                { 36.8, 27.3 }, { 40.1, 26.4 }, { 40.9, 25.0 }, { 37.9, 23.7 }, { 36.8, 22.5 }, { 39.6, 20.1 },
                { 43.5, 16.4 }, { 45.6, 13.8 }, { 41.1, 16.9 }, { 38.0, 15.6 }, { 41.9, 12.5 }, { 44.4, 8.9 },
                { 43.3, 5.4 }, { 41.4, 2.2 }, { 36.1, -5.3 }, { 38.7, -9.4 }
            },
            // 2. Africa mainland
            new double[,]
            {
                { 35.8, -5.8 }, { 36.8, 3.0 }, { 37.3, 9.8 }, { 33.9, 10.8 }, { 31.2, 20.0 }, { 31.2, 32.3 },
                { 27.5, 34.0 }, { 19.6, 37.2 }, { 15.6, 39.5 }, { 12.6, 43.3 }, { 11.8, 51.3 }, { 2.0, 45.3 },
                { -4.0, 39.7 }, { -11.0, 40.5 }, { -19.8, 35.0 }, { -26.0, 32.6 }, { -34.0, 25.6 }, { -34.8, 20.0 },
                { -33.9, 18.4 }, { -22.9, 14.5 }, { -12.5, 13.4 }, { -5.8, 12.2 }, { 4.0, 9.5 }, { 6.4, 3.4 },
                { 4.8, -7.5 }, { 8.5, -13.2 }, { 14.7, -17.4 }, { 21.0, -17.0 }, { 30.4, -9.6 }, { 34.0, -6.8 }
            },
            // 3. North & Central America mainland
            new double[,]
            {
                { 66.0, -168.0 }, { 71.3, -156.8 }, { 70.0, -130.0 }, { 68.5, -95.0 }, { 63.0, -90.0 }, { 52.0, -80.5 },
                { 62.5, -77.5 }, { 59.0, -64.0 }, { 52.0, -55.6 }, { 46.5, -60.5 }, { 44.6, -63.6 }, { 41.7, -70.0 },
                { 40.7, -74.0 }, { 35.2, -75.5 }, { 30.3, -81.4 }, { 25.2, -80.3 }, { 27.8, -82.8 }, { 30.0, -88.0 },
                { 29.0, -94.8 }, { 22.0, -97.7 }, { 19.2, -96.1 }, { 21.4, -87.0 }, { 16.0, -88.5 }, { 15.0, -83.2 },
                { 9.0, -79.5 }, { 7.5, -80.5 }, { 14.0, -91.5 }, { 16.8, -99.9 }, { 23.2, -106.4 }, { 31.5, -114.5 },
                { 23.0, -110.0 }, { 32.5, -117.1 }, { 37.8, -122.4 }, { 48.4, -124.7 }, { 55.0, -133.0 }, { 60.5, -149.5 },
                { 54.5, -163.0 }, { 60.0, -166.0 }
            },
            // 4. South America mainland
            new double[,]
            {
                { 11.0, -74.8 }, { 12.2, -71.5 }, { 10.5, -62.0 }, { 5.0, -52.5 }, { 0.5, -49.0 }, { -3.7, -38.5 },
                { -6.0, -35.0 }, { -13.0, -38.5 }, { -23.0, -43.2 }, { -33.7, -53.4 }, { -35.0, -57.0 }, { -42.5, -64.0 },
                { -52.0, -68.5 }, { -55.0, -67.0 }, { -52.5, -75.0 }, { -42.0, -74.0 }, { -33.0, -71.6 }, { -18.5, -70.4 },
                { -12.0, -77.1 }, { -4.5, -81.3 }, { -1.5, -80.8 }, { 5.0, -77.5 }, { 8.5, -77.3 }
            },
            // 5. Australia mainland
            new double[,]
            {
                { -12.4, 130.8 }, { -12.2, 136.8 }, { -17.0, 139.0 }, { -10.8, 142.5 }, { -19.3, 146.8 }, { -27.5, 153.5 },
                { -33.9, 151.3 }, { -37.5, 150.0 }, { -38.5, 144.8 }, { -35.0, 138.5 }, { -32.0, 133.0 }, { -33.9, 121.9 },
                { -34.4, 115.1 }, { -32.0, 115.8 }, { -22.0, 114.1 }, { -18.0, 122.2 }
            },
            // 6. Greenland
            new double[,]
            {
                { 60.0, -44.0 }, { 65.5, -37.5 }, { 72.0, -22.0 }, { 81.5, -18.0 }, { 82.8, -35.0 }, { 78.0, -68.0 },
                { 73.0, -56.0 }, { 64.2, -51.7 }
            },
            // 7. Great Britain
            new double[,]
            {
                { 50.1, -5.5 }, { 51.4, -3.2 }, { 52.8, -4.1 }, { 54.5, -3.5 }, { 56.0, -4.8 }, { 58.6, -3.1 },
                { 57.6, -1.8 }, { 56.0, -2.7 }, { 54.5, -0.8 }, { 52.7, 1.7 }, { 51.1, 1.4 }, { 50.6, -1.8 }
            },
            // 8. Ireland
            new double[,]
            {
                { 51.6, -9.5 }, { 53.2, -9.8 }, { 55.2, -7.4 }, { 54.6, -5.6 }, { 52.2, -6.4 }
            },
            // 9. Iceland
            new double[,]
            {
                { 63.4, -19.0 }, { 64.2, -22.5 }, { 66.2, -23.0 }, { 66.3, -15.0 }, { 64.5, -14.0 }
            },
            // 10. Japan (main islands chain)
            new double[,]
            {
                { 31.4, 130.5 }, { 33.8, 130.2 }, { 35.5, 135.5 }, { 38.5, 139.5 }, { 43.4, 141.3 }, { 45.4, 141.9 },
                { 43.2, 145.6 }, { 41.3, 141.4 }, { 38.3, 141.5 }, { 35.6, 140.8 }, { 34.4, 136.9 }, { 32.8, 132.8 }
            },
            // 11. Madagascar
            new double[,]
            {
                { -12.0, 49.3 }, { -15.5, 50.4 }, { -24.5, 47.2 }, { -25.5, 45.2 }, { -20.3, 44.3 }, { -15.7, 46.3 }
            },
            // 12. Sri Lanka
            new double[,]
            {
                { 9.7, 80.1 }, { 8.0, 81.6 }, { 6.0, 80.5 }, { 7.2, 79.8 }
            },
            // 13. Sumatra
            new double[,]
            {
                { 5.5, 95.3 }, { 3.5, 99.0 }, { -1.0, 104.2 }, { -5.9, 105.9 }, { -5.5, 104.5 }, { 1.5, 98.0 }
            },
            // 14. Java
            new double[,]
            {
                { -6.0, 105.9 }, { -6.9, 112.8 }, { -8.5, 114.4 }, { -8.2, 111.0 }, { -7.0, 106.5 }
            },
            // 15. Borneo
            new double[,]
            {
                { 6.9, 117.0 }, { 5.2, 119.0 }, { -3.5, 116.2 }, { -3.4, 111.0 }, { 1.5, 109.2 }, { 4.2, 113.8 }
            },
            // 16. Papua New Guinea
            new double[,]
            {
                { -1.5, 131.0 }, { -2.5, 141.0 }, { -6.5, 147.5 }, { -10.5, 150.5 }, { -8.5, 143.0 }, { -4.5, 135.5 }
            },
            // 17. New Zealand
            new double[,]
            {
                { -34.5, 172.7 }, { -37.7, 178.5 }, { -41.3, 175.2 }, { -46.5, 168.0 }, { -43.0, 170.5 }, { -38.5, 174.5 }
            },
            // 18. Taiwan & Philippines Luzon
            new double[,]
            {
                { 25.3, 121.6 }, { 22.0, 120.8 }, { 23.0, 120.1 }, { 24.8, 121.0 }
            },
            new double[,]
            {
                { 18.5, 121.2 }, { 14.0, 123.8 }, { 12.8, 123.5 }, { 14.6, 120.4 }, { 17.5, 120.4 }
            },
            // 19. Cuba
            new double[,]
            {
                { 21.8, -84.9 }, { 23.2, -81.0 }, { 20.2, -74.2 }, { 19.9, -77.5 }, { 21.5, -82.0 }
            },
            // 20. Zealand & Gotland (European islands)
            new double[,]
            {
                { 55.1, 11.4 }, { 56.0, 12.6 }, { 55.5, 12.4 }, { 55.0, 12.1 }
            },
            new double[,]
            {
                { 57.0, 18.2 }, { 57.9, 19.0 }, { 57.4, 18.8 }
            }
        };

        private static readonly double[][,] _seaCutoutRings = new double[][,]
        {
            // Black Sea + Sea of Azov (detailed Crimea, Azov, Taganrog Bay below Rostov-on-Don 47.22N, 39.71E)
            new double[,]
            {
                { 41.15, 29.05 }, { 42.1, 27.9 }, { 43.2, 27.95 }, { 44.2, 28.65 }, { 45.2, 29.7 },
                { 46.45, 30.75 }, { 46.6, 32.3 }, { 46.1, 33.4 }, { 45.4, 32.5 }, { 44.5, 33.5 },
                { 44.4, 34.15 }, { 45.0, 35.4 }, { 45.2, 36.45 }, { 45.42, 36.68 },
                { 45.7, 35.0 }, { 46.2, 35.1 }, { 46.75, 36.8 }, { 47.08, 37.55 }, { 47.18, 39.25 },
                { 46.9, 38.9 }, { 46.7, 38.25 }, { 45.9, 38.0 }, { 45.35, 37.05 },
                { 44.9, 37.3 }, { 44.65, 37.8 }, { 44.1, 39.05 }, { 43.58, 39.72 }, { 42.9, 41.0 },
                { 41.65, 41.63 }, { 41.02, 39.72 }, { 41.32, 36.33 }, { 42.02, 35.15 }, { 41.9, 33.9 }, { 41.2, 31.4 }
            },
            // Caspian Sea
            new double[,]
            {
                { 36.7, 53.0 }, { 37.5, 49.5 }, { 40.4, 50.0 }, { 44.0, 47.6 }, { 46.4, 48.2 }, { 47.0, 52.0 },
                { 44.8, 51.0 }, { 41.6, 52.6 }, { 39.0, 53.3 }
            },
            // Lake Ladoga
            new double[,]
            {
                { 60.0, 31.1 }, { 61.1, 30.0 }, { 61.7, 31.5 }, { 60.8, 32.8 }
            }
        };

        private static readonly Dictionary<string, string> _ruCityMap = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase)
        {
            { "Rostov-on-Don", "Ростов-на-Дону" },
            { "Rostov on Don", "Ростов-на-Дону" },
            { "Moscow", "Москва" },
            { "Saint Petersburg", "Санкт-Петербург" },
            { "St Petersburg", "Санкт-Петербург" },
            { "St. Petersburg", "Санкт-Петербург" },
            { "Krasnodar", "Краснодар" },
            { "Kazan", "Казань" },
            { "Novosibirsk", "Новосибирск" },
            { "Yekaterinburg", "Екатеринбург" },
            { "Ekaterinburg", "Екатеринбург" },
            { "Nizhny Novgorod", "Нижний Новгород" },
            { "Samara", "Самара" },
            { "Voronezh", "Воронеж" },
            { "Volgograd", "Волгоград" },
            { "Sochi", "Сочи" },
            { "Ufa", "Уфа" },
            { "Perm", "Пермь" },
            { "Chelyabinsk", "Челябинск" },
            { "Omsk", "Омск" },
            { "Krasnoyarsk", "Красноярск" },
            { "Kaliningrad", "Калининград" },
            { "Murmansk", "Мурманск" },
            { "Vladivostok", "Владивосток" },
            { "Saratov", "Саратов" },
            { "Tyumen", "Тюмень" },
            { "Tolyatti", "Тольятти" },
            { "Izhevsk", "Ижевск" },
            { "Barnaul", "Барнаул" },
            { "Ulyanovsk", "Ульяновск" },
            { "Irkutsk", "Иркутск" },
            { "Khabarovsk", "Хабаровск" },
            { "Yaroslavl", "Ярославль" },
            { "Makhachkala", "Махачкала" },
            { "Tomsk", "Томск" },
            { "Orenburg", "Оренбург" },
            { "Kemerovo", "Кемерово" },
            { "Novokuznetsk", "Новокузнецк" },
            { "Ryazan", "Рязань" },
            { "Astrakhan", "Астрахань" },
            { "Penza", "Пенза" },
            { "Lipetsk", "Липецк" },
            { "Tula", "Тула" },
            { "Kirov", "Киров" },
            { "Cheboksary", "Чебоксары" },
            { "Kursk", "Курск" },
            { "Stavropol", "Ставрополь" },
            { "Belgorod", "Белгород" },
            { "Taganrog", "Таганрог" },
            { "Shakhty", "Шахты" },
            { "Helsinki", "Хельсинки" },
            { "Stockholm", "Стокгольм" },
            { "Frankfurt", "Франкфурт" },
            { "Frankfurt am Main", "Франкфурт" },
            { "Amsterdam", "Амстердам" },
            { "Warsaw", "Варшава" },
            { "Berlin", "Берлин" },
            { "Minsk", "Минск" },
            { "Almaty", "Алматы" },
            { "Astana", "Астана" },
            { "Paris", "Париж" },
            { "London", "Лондон" },
            { "Vienna", "Вена" },
            { "Prague", "Прага" },
            { "Zurich", "Цюрих" },
            { "Tallinn", "Таллин" },
            { "Riga", "Рига" },
            { "Vilnius", "Вильнюс" },
            { "Istanbul", "Стамбул" },
            { "Singapore", "Сингапур" },
            { "Tokyo", "Токио" },
            { "New York", "Нью-Йорк" },
            { "Los Angeles", "Лос-Анджелес" },
            { "Milan", "Милан" },
            { "Madrid", "Мадрид" },
            { "Sofia", "София" },
            { "Bucharest", "Бухарест" },
            { "Oslo", "Осло" },
            { "Copenhagen", "Копенгаген" },
            { "Dublin", "Дублин" },
            { "Brussels", "Брюссель" },
            { "Lisbon", "Лиссабон" },
            { "Nuremberg", "Нюрнберг" },
            { "Falkenstein", "Фалькенштейн" },
            { "Munich", "Мюнхен" },
            { "Düsseldorf", "Дюссельдорф" },
            { "Dusseldorf", "Дюссельдорф" },
            { "Rotterdam", "Роттердам" },
            { "The Hague", "Гаага" },
            { "Malmö", "Мальмё" },
            { "Malmo", "Мальмё" },
            { "Gothenburg", "Гётеборг" },
            { "Espoo", "Эспоо" },
            { "Tampere", "Тампере" },
            { "Kista", "Стокгольм" },
            { "Solna", "Стокгольм" },
            { "Bromma", "Стокгольм" },
            { "Bangalore", "Бангалор" },
            { "Bengaluru", "Бангалор" },
            { "Mumbai", "Мумбаи" },
            { "Delhi", "Дели" },
            { "New Delhi", "Дели" },
            { "Chennai", "Ченнаи" },
            { "Hyderabad", "Хайдарабад" },
            { "Seoul", "Сеул" },
            { "Hong Kong", "Гонконг" },
            { "Bangkok", "Бангкок" },
            { "Dubai", "Дубай" },
            { "Sydney", "Сидней" },
            { "Toronto", "Торонто" },
            { "São Paulo", "Сан-Паулу" },
            { "Sao Paulo", "Сан-Паулу" },
            { "Kyiv", "Киев" },
            { "Kiev", "Киев" },
            { "Lagos", "Лагос" }
        };

        private static string CleanRussianCityName(string rawCity, string rawRegion)
        {
            string s = string.IsNullOrEmpty(rawCity) ? "" : rawCity.Trim();
            if (!string.IsNullOrEmpty(s))
            {
                s = s.Replace("\u00AB", "").Replace("\u00BB", "").Replace("\"", "").Replace("'", "").Trim();
                string[] prefixes = new string[]
                {
                    "муниципальное образование ",
                    "городской округ ",
                    "городское поселение ",
                    "сельское поселение ",
                    "рабочий посёлок ",
                    "посёлок городского типа ",
                    "город ",
                    "г. "
                };
                bool changed = true;
                while (changed && s.Length > 0)
                {
                    changed = false;
                    for (int i = 0; i < prefixes.Length; i++)
                    {
                        if (s.StartsWith(prefixes[i], StringComparison.OrdinalIgnoreCase))
                        {
                            s = s.Substring(prefixes[i].Length).Trim();
                            changed = true;
                            break;
                        }
                    }
                }
                string mapped;
                if (_ruCityMap.TryGetValue(s, out mapped))
                {
                    s = mapped;
                }
            }
            if (string.IsNullOrEmpty(s) && !string.IsNullOrEmpty(rawRegion))
            {
                s = rawRegion.Trim();
            }
            return s;
        }

        private static string FetchDirectJson(string url, int timeoutMs)
        {
            return FetchHttpJsonInternal(url, null, timeoutMs);
        }

        private static string FetchProxiedJson(string url, string proxyUrl, int timeoutMs)
        {
            return FetchHttpJsonInternal(url, proxyUrl, timeoutMs);
        }

        private static string FetchHttpJsonInternal(string url, string proxyUrl, int timeoutMs)
        {
            try
            {
                HttpWebRequest req = (HttpWebRequest)WebRequest.Create(url);
                req.Method = "GET";
                req.Proxy = string.IsNullOrEmpty(proxyUrl) ? null : new WebProxy(proxyUrl);
                req.Timeout = timeoutMs;
                req.ReadWriteTimeout = timeoutMs;
                req.KeepAlive = false;
                req.UserAgent = "UnityMeshVPN/3.8";
                using (HttpWebResponse resp = (HttpWebResponse)req.GetResponse())
                using (StreamReader sr = new StreamReader(resp.GetResponseStream(), Encoding.UTF8))
                {
                    return sr.ReadToEnd();
                }
            }
            catch
            {
                return "";
            }
        }

        public static bool TryGuessCityFromLabel(string label, out string city, out double lat, out double lon)
        {
            city = "";
            lat = 0.0;
            lon = 0.0;
            if (string.IsNullOrWhiteSpace(label)) return false;
            string l = label.ToLowerInvariant();
            if (l.Contains("швец") || l.Contains("sweden") || l.Contains("stockholm") || l.Contains("стокгольм") || l.Contains("🇸🇪")) { city = "Стокгольм"; lat = 59.3293; lon = 18.0686; return true; }
            if (l.Contains("нидерланд") || l.Contains("голланд") || l.Contains("netherlands") || l.Contains("holland") || l.Contains("amsterdam") || l.Contains("амстердам") || l.Contains("🇳🇱")) { city = "Амстердам"; lat = 52.3676; lon = 4.9041; return true; }
            if (l.Contains("герман") || l.Contains("germany") || l.Contains("frankfurt") || l.Contains("франкфурт") || l.Contains("berlin") || l.Contains("берлин") || l.Contains("munich") || l.Contains("мюнхен") || l.Contains("nuremberg") || l.Contains("🇩🇪")) { city = "Франкфурт"; lat = 50.1109; lon = 8.6821; return true; }
            if (l.Contains("финлянд") || l.Contains("finland") || l.Contains("helsinki") || l.Contains("хельсинки") || l.Contains("🇫🇮")) { city = "Хельсинки"; lat = 60.1699; lon = 24.9384; return true; }
            if (l.Contains("польш") || l.Contains("poland") || l.Contains("warsaw") || l.Contains("варшава") || l.Contains("🇵🇱")) { city = "Варшава"; lat = 52.2297; lon = 21.0122; return true; }
            if (l.Contains("франц") || l.Contains("france") || l.Contains("paris") || l.Contains("париж") || l.Contains("🇫🇷")) { city = "Париж"; lat = 48.8566; lon = 2.3522; return true; }
            if (l.Contains("великобрит") || l.Contains("англ") || l.Contains("britain") || l.Contains("london") || l.Contains("лондон") || l.Contains("🇬🇧")) { city = "Лондон"; lat = 51.5072; lon = -0.1276; return true; }
            if (l.Contains("сша") || l.Contains("америк") || l.Contains("usa") || l.Contains("united states") || l.Contains("new york") || l.Contains("нью-йорк") || l.Contains("🇺🇸")) { city = "Нью-Йорк"; lat = 40.7128; lon = -74.0060; return true; }
            if (l.Contains("турц") || l.Contains("turkey") || l.Contains("istanbul") || l.Contains("стамбул") || l.Contains("🇹🇷")) { city = "Стамбул"; lat = 41.0082; lon = 28.9784; return true; }
            if (l.Contains("япон") || l.Contains("japan") || l.Contains("tokyo") || l.Contains("токио") || l.Contains("🇯🇵")) { city = "Токио"; lat = 35.6762; lon = 139.6503; return true; }
            if (l.Contains("сингапур") || l.Contains("singapore") || l.Contains("🇸🇬")) { city = "Сингапур"; lat = 1.3521; lon = 103.8198; return true; }
            if (l.Contains("швейцар") || l.Contains("switzerland") || l.Contains("zurich") || l.Contains("цюрих") || l.Contains("🇨🇭")) { city = "Цюрих"; lat = 47.3769; lon = 8.5417; return true; }
            if (l.Contains("эстон") || l.Contains("estonia") || l.Contains("tallinn") || l.Contains("таллин") || l.Contains("🇪🇪")) { city = "Таллин"; lat = 59.4370; lon = 24.7536; return true; }
            if (l.Contains("латв") || l.Contains("latvia") || l.Contains("riga") || l.Contains("рига") || l.Contains("🇱🇻")) { city = "Рига"; lat = 56.9496; lon = 24.1052; return true; }
            if (l.Contains("литв") || l.Contains("lithuania") || l.Contains("vilnius") || l.Contains("вильнюс") || l.Contains("🇱🇹")) { city = "Вильнюс"; lat = 54.6872; lon = 25.2797; return true; }
            if (l.Contains("чех") || l.Contains("czech") || l.Contains("prague") || l.Contains("прага") || l.Contains("🇨🇿")) { city = "Прага"; lat = 50.0755; lon = 14.4378; return true; }
            if (l.Contains("австр") || l.Contains("austria") || l.Contains("vienna") || l.Contains("вена") || l.Contains("🇦🇹")) { city = "Вена"; lat = 48.2082; lon = 16.3738; return true; }
            if (l.Contains("итал") || l.Contains("italy") || l.Contains("milan") || l.Contains("милан") || l.Contains("🇮🇹")) { city = "Милан"; lat = 45.4642; lon = 9.1900; return true; }
            if (l.Contains("испан") || l.Contains("spain") || l.Contains("madrid") || l.Contains("мадрид") || l.Contains("🇪🇸")) { city = "Мадрид"; lat = 40.4168; lon = -3.7038; return true; }
            if (l.Contains("казах") || l.Contains("kazakhstan") || l.Contains("almaty") || l.Contains("алматы") || l.Contains("🇰🇿")) { city = "Алматы"; lat = 43.2220; lon = 76.8512; return true; }
            if (l.Contains("норвег") || l.Contains("norway") || l.Contains("oslo") || l.Contains("осло") || l.Contains("🇳🇴")) { city = "Осло"; lat = 59.9139; lon = 10.7522; return true; }
            if (l.Contains("дани") || l.Contains("denmark") || l.Contains("copenhagen") || l.Contains("копенгаген") || l.Contains("🇩🇰")) { city = "Копенгаген"; lat = 55.6761; lon = 12.5683; return true; }
            if (l.Contains("ирланд") || l.Contains("ireland") || l.Contains("dublin") || l.Contains("дублин") || l.Contains("🇮🇪")) { city = "Дублин"; lat = 53.3498; lon = -6.2603; return true; }
            if (l.Contains("инди") || l.Contains("india") || l.Contains("bangalore") || l.Contains("bengaluru") || l.Contains("бангалор") || l.Contains("mumbai") || l.Contains("мумбаи") || l.Contains("🇮🇳")) { city = "Бангалор"; lat = 12.9716; lon = 77.5946; return true; }
            if (l.Contains("нигер") || l.Contains("nigeria") || l.Contains("lagos") || l.Contains("лагос") || l.Contains("🇳🇬")) { city = "Лагос"; lat = 6.5244; lon = 3.3792; return true; }
            if (l.Contains("украин") || l.Contains("ukraine") || l.Contains("kyiv") || l.Contains("kiev") || l.Contains("киев") || l.Contains("🇺🇦")) { city = "Киев"; lat = 50.4501; lon = 30.5234; return true; }
            if (l.Contains("оаэ") || l.Contains("эмират") || l.Contains("dubai") || l.Contains("дубай") || l.Contains("uae") || l.Contains("🇦🇪")) { city = "Дубай"; lat = 25.2048; lon = 55.2708; return true; }
            if (l.Contains("коре") || l.Contains("korea") || l.Contains("seoul") || l.Contains("сеул") || l.Contains("🇰🇷")) { city = "Сеул"; lat = 37.5665; lon = 126.9780; return true; }
            if (l.Contains("гонконг") || l.Contains("hong kong") || l.Contains("🇭🇰")) { city = "Гонконг"; lat = 22.3193; lon = 114.1694; return true; }
            if (l.Contains("австрал") || l.Contains("australia") || l.Contains("sydney") || l.Contains("сидней") || l.Contains("🇦🇺")) { city = "Сидней"; lat = -33.8688; lon = 151.2093; return true; }
            if (l.Contains("канад") || l.Contains("canada") || l.Contains("toronto") || l.Contains("торонто") || l.Contains("🇨🇦")) { city = "Торонто"; lat = 43.6532; lon = -79.3832; return true; }
            return false;
        }

        private static bool TryParseGeoResponseJson(string raw, out string outIp, out string outCity, out double outLat, out double outLon, bool allowRegionFallback)
        {
            outIp = "";
            outCity = "";
            outLat = 0.0;
            outLon = 0.0;
            if (string.IsNullOrEmpty(raw)) return false;
            try
            {
                JavaScriptSerializer ser = new JavaScriptSerializer();
                Dictionary<string, object> d = ser.Deserialize<Dictionary<string, object>>(raw);
                if (d == null) return false;
                if (d.ContainsKey("success") && !Convert.ToBoolean(d["success"])) return false;
                if (d.ContainsKey("status") && !string.Equals(GetStr(d, "status"), "success", StringComparison.OrdinalIgnoreCase)) return false;

                double lat = 0.0, lon = 0.0;
                bool hasCoords = (TryParseGeoDouble(d, "latitude", out lat) && TryParseGeoDouble(d, "longitude", out lon)) ||
                                 (TryParseGeoDouble(d, "lat", out lat) && TryParseGeoDouble(d, "lon", out lon));
                if (!hasCoords) return false;

                string fallback = allowRegionFallback ? GetStr(d, "region") : "";
                if (string.IsNullOrEmpty(fallback)) fallback = GetStr(d, "country");
                string city = CleanRussianCityName(GetStr(d, "city"), fallback);
                if (string.IsNullOrEmpty(city)) return false;

                outIp = GetStr(d, "ip");
                if (string.IsNullOrEmpty(outIp)) outIp = GetStr(d, "query");
                outCity = city;
                outLat = lat;
                outLon = lon;
                return true;
            }
            catch
            {
                return false;
            }
        }

        private static bool TryParseGeoDouble(Dictionary<string, object> d, string key, out double val)
        {
            val = 0.0;
            object obj;
            if (d == null || !d.TryGetValue(key, out obj) || obj == null) return false;
            return double.TryParse(Convert.ToString(obj, CultureInfo.InvariantCulture), NumberStyles.Float, CultureInfo.InvariantCulture, out val);
        }

        private void ApplyResolvedDestGeo(string city, double lat, double lon, string destKey, bool isFallback)
        {
            _resolvedDestKey = destKey ?? "";
            _destGeoCache[_resolvedDestKey] = new DestGeoEntry
            {
                City = city,
                Lat = lat,
                Lon = lon,
                SavedTicks = DateTime.UtcNow.Ticks,
                IsFallback = isFallback
            };

            _switchRequestedByAction = false;
            double distDeg = Math.Abs(lat - _dispDestLat) + Math.Abs(lon - _dispDestLon);
            bool cityChanged = !string.Equals(city, _dispDestCity, StringComparison.Ordinal);

            if (_modalDialogOpen)
            {
                _destCity = city;
                _destLat = lat;
                _destLon = lon;
                if (distDeg > 0.35 || cityChanged)
                {
                    _queuedDestCity = city;
                    _queuedDestLat = lat;
                    _queuedDestLon = lon;
                    _queuedSwitchPending = true;
                }
            }
            else if (_mapRetractHoldAtOrigin && _mapInitialSynced && IsWindowActivelyShown())
            {
                StartLaunchFromOriginToDest(lat, lon, city);
            }
            else
            {
                bool canAnimateSwitch = _mapInitialSynced && IsWindowActivelyShown() &&
                                        (_mapVisualMode == "on" || _mapTargetShowRoute) &&
                                        (_mapArcProgress > 0.15 || _mapSwitchActive) &&
                                        (distDeg > 0.35 || cityChanged);

                if (canAnimateSwitch)
                {
                    StartDestSwitchTransition(lat, lon, city);
                }
                else
                {
                    _destCity = city;
                    _destLat = lat;
                    _destLon = lon;
                    _dispDestCity = city;
                    _dispDestLat = lat;
                    _dispDestLon = lon;
                    double w = (_mapCanvas != null && _mapCanvas.ActualWidth > 60.0) ? _mapCanvas.ActualWidth : 394.0;
                    double h = (_mapCanvas != null && _mapCanvas.ActualHeight > 60.0) ? _mapCanvas.ActualHeight : 170.0;
                    if (!_mapAnimActive && !_mapSwitchActive)
                    {
                        ComputeRouteCameraTarget(_originLat, _originLon, _dispDestLat, _dispDestLon, w, h, !_mapTargetShowRoute, out _camCx, out _camCy, out _camLogScale);
                        _camInitialized = true;
                    }
                    RenderRouteMap();
                }
            }

            if (_lastStatus != null && _lastStatus.VpnEnabled && _statusSub != null)
            {
                string profLabel = !string.IsNullOrEmpty(_lastStatus.ActiveProfileLabel) ? _lastStatus.ActiveProfileLabel : "XHTTP :443 (TLS)";
                string pinTag = "";
                if (!string.IsNullOrEmpty(_lastStatus.PreferredProfile) && _lastStatus.PreferredProfile != "auto")
                {
                    if (_lastStatus.PreferredProfile.StartsWith("sub_auto_"))
                    {
                        pinTag = " \u2022 автоподбор";
                    }
                    else
                    {
                        pinTag = (_lastStatus.PreferredProfile == _lastStatus.ActiveProfile)
                            ? " \u2022 закреплён"
                            : " \u2022 резерв (аварийно)";
                    }
                }
                string heroSub = city + " \u2022 " + profLabel + pinTag;
                _lastHeroSub = heroSub;
                _statusSub.Text = heroSub;
                _statusSub.ToolTip = heroSub;
            }
        }

        private void RefreshOriginGeoAsync(bool force)
        {
            if (_geoInFlight || _allowClose) return;
            if (_lastStatus != null && _lastStatus.VpnEnabled && _lastStatus.FullVpn)
            {
                if (!_hasOriginGeo)
                {
                    _originCity = "Москва";
                    _originLat = 55.7558;
                    _originLon = 37.6173;
                    if (!_mapAnimActive && !_mapSwitchActive)
                    {
                        double w = (_mapCanvas != null && _mapCanvas.ActualWidth > 60.0) ? _mapCanvas.ActualWidth : 394.0;
                        double h = (_mapCanvas != null && _mapCanvas.ActualHeight > 60.0) ? _mapCanvas.ActualHeight : 170.0;
                        ComputeRouteCameraTarget(_originLat, _originLon, _dispDestLat, _dispDestLon, w, h, !_mapTargetShowRoute, out _camCx, out _camCy, out _camLogScale);
                        _camInitialized = true;
                    }
                    RenderRouteMap();
                }
                return;
            }
            if (!force && _hasOriginGeo)
            {
                long elapsed = DateTime.UtcNow.Ticks - _lastGeoSuccessTicks;
                if (elapsed < TimeSpan.FromSeconds(120).Ticks) return;
            }
            _geoInFlight = true;

            Task.Factory.StartNew(delegate()
            {
                string foundIp = "";
                string foundCity = "";
                double foundLat = 0.0;
                double foundLon = 0.0;
                bool ok = TryParseGeoResponseJson(FetchDirectJson("https://ipwho.is/?lang=ru", 4500), out foundIp, out foundCity, out foundLat, out foundLon, true);
                if (!ok)
                {
                    ok = TryParseGeoResponseJson(FetchDirectJson("https://get.geojs.io/v1/ip/geo.json", 4500), out foundIp, out foundCity, out foundLat, out foundLon, true);
                }

                this.Dispatcher.BeginInvoke(new Action(delegate()
                {
                    _geoInFlight = false;
                    if (_allowClose) return;
                    bool fullVpnNow = (_lastStatus != null && _lastStatus.VpnEnabled && _lastStatus.FullVpn);
                    if (ok && !fullVpnNow)
                    {
                        _originIp = foundIp;
                        _originCity = foundCity;
                        _originLat = foundLat;
                        _originLon = foundLon;
                        _hasOriginGeo = true;
                        _lastGeoSuccessTicks = DateTime.UtcNow.Ticks;
                    }
                    else if (!_hasOriginGeo)
                    {
                        _originCity = "Москва";
                        _originLat = 55.7558;
                        _originLon = 37.6173;
                    }
                    if (!_mapAnimActive && !_mapSwitchActive)
                    {
                        double w = (_mapCanvas != null && _mapCanvas.ActualWidth > 60.0) ? _mapCanvas.ActualWidth : 394.0;
                        double h = (_mapCanvas != null && _mapCanvas.ActualHeight > 60.0) ? _mapCanvas.ActualHeight : 170.0;
                        ComputeRouteCameraTarget(_originLat, _originLon, _dispDestLat, _dispDestLon, w, h, !_mapTargetShowRoute, out _camCx, out _camCy, out _camLogScale);
                        _camInitialized = true;
                    }
                    RenderRouteMap();
                }));
            });
        }

        private void RefreshDestGeoAsync(bool force, string activeProfileId, string activeProfileLabel, string serverHost, bool vpnEnabled)
        {
            if (_allowClose) return;
            string destKey = (vpnEnabled ? "on|" : "off|") + (activeProfileId ?? "") + "|" + (serverHost ?? "");
            if (!force && destKey == _resolvedDestKey)
            {
                DestGeoEntry curCached;
                if (!_destGeoCache.TryGetValue(destKey, out curCached) || !curCached.IsFallback ||
                    (DateTime.UtcNow.Ticks - curCached.SavedTicks) < TimeSpan.FromSeconds(30).Ticks)
                {
                    return;
                }
            }

            DestGeoEntry cached;
            if (!force && _destGeoCache.TryGetValue(destKey, out cached))
            {
                long ttlTicks = cached.IsFallback ? TimeSpan.FromSeconds(30).Ticks : TimeSpan.FromMinutes(10).Ticks;
                if ((DateTime.UtcNow.Ticks - cached.SavedTicks) < ttlTicks)
                {
                    ApplyResolvedDestGeo(cached.City, cached.Lat, cached.Lon, destKey, cached.IsFallback);
                    return;
                }
            }

            if (_destGeoInFlight)
            {
                _pendingDestKey = destKey;
                return;
            }
            _destGeoInFlight = true;
            _pendingDestKey = destKey;

            Task.Factory.StartNew(delegate()
            {
                string outDestCity = "";
                double outDestLat = 0.0;
                double outDestLon = 0.0;
                bool hasDest = false;
                bool isFallback = false;

                if (vpnEnabled)
                {
                    string dummyIp;
                    string proxyUrl = "http://127.0.0.1:10813";
                    hasDest = TryParseGeoResponseJson(FetchProxiedJson("https://ipwho.is/?lang=ru", proxyUrl, 4500), out dummyIp, out outDestCity, out outDestLat, out outDestLon, false);
                    if (!hasDest)
                    {
                        hasDest = TryParseGeoResponseJson(FetchProxiedJson("https://get.geojs.io/v1/ip/geo.json", proxyUrl, 4500), out dummyIp, out outDestCity, out outDestLat, out outDestLon, false);
                    }
                    if (!hasDest)
                    {
                        hasDest = TryParseGeoResponseJson(FetchProxiedJson("http://ip-api.com/json/?lang=ru&fields=status,city,country,lat,lon,query", proxyUrl, 4500), out dummyIp, out outDestCity, out outDestLat, out outDestLon, false);
                    }
                }

                if (!hasDest)
                {
                    if (string.IsNullOrEmpty(serverHost) ||
                        serverHost == "77.232.143.169" ||
                        serverHost.EndsWith("unitymesh.bond", StringComparison.OrdinalIgnoreCase))
                    {
                        outDestCity = "Хельсинки";
                        outDestLat = 60.1699;
                        outDestLon = 24.9384;
                        hasDest = true;
                        if (vpnEnabled) isFallback = true;
                    }
                    else
                    {
                        try
                        {
                            string queryHost = serverHost;
                            System.Net.IPAddress parsedIp;
                            if (!System.Net.IPAddress.TryParse(serverHost, out parsedIp))
                            {
                                System.Net.IPAddress[] addrs = Dns.GetHostAddresses(serverHost);
                                foreach (System.Net.IPAddress ipAddr in addrs)
                                {
                                    if (ipAddr.AddressFamily == AddressFamily.InterNetwork)
                                    {
                                        queryHost = ipAddr.ToString();
                                        break;
                                    }
                                }
                            }
                            string dummyIp;
                            hasDest = TryParseGeoResponseJson(FetchDirectJson("https://ipwho.is/" + Uri.EscapeDataString(queryHost) + "?lang=ru", 4000), out dummyIp, out outDestCity, out outDestLat, out outDestLon, false);
                        }
                        catch { }

                        if (!hasDest)
                        {
                            string gCity;
                            double gLat, gLon;
                            if (TryGuessCityFromLabel(activeProfileLabel, out gCity, out gLat, out gLon))
                            {
                                outDestCity = gCity;
                                outDestLat = gLat;
                                outDestLon = gLon;
                                hasDest = true;
                                isFallback = true;
                            }
                        }
                    }
                }

                this.Dispatcher.BeginInvoke(new Action(delegate()
                {
                    _destGeoInFlight = false;
                    if (_allowClose) return;
                    if (hasDest)
                    {
                        ApplyResolvedDestGeo(outDestCity, outDestLat, outDestLon, destKey, isFallback);
                    }
                    if (!string.IsNullOrEmpty(_pendingDestKey) && _pendingDestKey != destKey && _lastStatus != null)
                    {
                        RefreshDestGeoAsync(false, _lastStatus.ActiveProfile, _lastStatus.ActiveProfileLabel, _lastStatus.ServerHost, _lastStatus.VpnEnabled);
                    }
                }));
            });
        }

        private static double MercatorY(double latDeg)
        {
            double clamped = Math.Max(-80.0, Math.Min(80.0, latDeg));
            double rad = clamped * Math.PI / 180.0;
            return Math.Log(Math.Tan(Math.PI / 4.0 + rad / 2.0));
        }

        private static System.Windows.Point ProjectGeoPoint(double lat, double lon, double minLon, double maxLon, double minMercY, double maxMercY, double w, double h)
        {
            double x = ((lon - minLon) / Math.Max(0.001, maxLon - minLon)) * w;
            double my = MercatorY(lat);
            double y = (1.0 - ((my - minMercY) / Math.Max(0.001, maxMercY - minMercY))) * h;
            return new System.Windows.Point(x, y);
        }

        private static double Clamp01(double v)
        {
            return (v < 0.0) ? 0.0 : ((v > 1.0) ? 1.0 : v);
        }

        private static double Lerp(double a, double b, double t)
        {
            return a + (b - a) * t;
        }

        private static double EaseOutCubic(double t)
        {
            double u = 1.0 - Clamp01(t);
            return 1.0 - u * u * u;
        }

        private static double EaseInOutCubic(double t)
        {
            t = Clamp01(t);
            return (t < 0.5) ? (4.0 * t * t * t) : (1.0 - Math.Pow(-2.0 * t + 2.0, 3.0) / 2.0);
        }

        private static double EaseInOutQuart(double t)
        {
            t = Clamp01(t);
            return (t < 0.5) ? (8.0 * t * t * t * t) : (1.0 - Math.Pow(-2.0 * t + 2.0, 4.0) / 2.0);
        }

        private static double EaseOutQuint(double t)
        {
            double u = 1.0 - Clamp01(t);
            return 1.0 - u * u * u * u * u;
        }

        private static double EaseInOutQuint(double t)
        {
            t = Clamp01(t);
            if (t < 0.5) return 16.0 * t * t * t * t * t;
            double u = -2.0 * t + 2.0;
            return 1.0 - (u * u * u * u * u) * 0.5;
        }

        private static WpfColor LerpColor(WpfColor a, WpfColor b, double t)
        {
            double u = Clamp01(t);
            return WpfColor.FromArgb(
                (byte)Math.Round(a.A + (b.A - a.A) * u),
                (byte)Math.Round(a.R + (b.R - a.R) * u),
                (byte)Math.Round(a.G + (b.G - a.G) * u),
                (byte)Math.Round(a.B + (b.B - a.B) * u));
        }

        private static System.Windows.Point EvalQuadBezier(System.Windows.Point p0, System.Windows.Point ctrl, System.Windows.Point p1, double u)
        {
            double inv = 1.0 - u;
            return new System.Windows.Point(
                inv * inv * p0.X + 2.0 * inv * u * ctrl.X + u * u * p1.X,
                inv * inv * p0.Y + 2.0 * inv * u * ctrl.Y + u * u * p1.Y);
        }

        private static Geometry BuildQuadSubArcGeometry(System.Windows.Point p0, System.Windows.Point ctrl, System.Windows.Point p1,
            double u0, double u1, out System.Windows.Point endPt)
        {
            double a0x = p0.X + (ctrl.X - p0.X) * u1;
            double a0y = p0.Y + (ctrl.Y - p0.Y) * u1;
            double a1x = ctrl.X + (p1.X - ctrl.X) * u1;
            double a1y = ctrl.Y + (p1.Y - ctrl.Y) * u1;
            endPt = new System.Windows.Point(a0x + (a1x - a0x) * u1, a0y + (a1y - a0y) * u1);

            System.Windows.Point segStart = p0;
            System.Windows.Point segCtrl = new System.Windows.Point(a0x, a0y);
            if (u0 > 0.001 && u1 > u0)
            {
                double v = u0 / u1;
                double q0x = p0.X + (a0x - p0.X) * v;
                double q0y = p0.Y + (a0y - p0.Y) * v;
                double q1x = a0x + (endPt.X - a0x) * v;
                double q1y = a0y + (endPt.Y - a0y) * v;
                segStart = new System.Windows.Point(q0x + (q1x - q0x) * v, q0y + (q1y - q0y) * v);
                segCtrl = new System.Windows.Point(q1x, q1y);
            }

            PathGeometry g = new PathGeometry();
            PathFigure f = new PathFigure();
            f.StartPoint = segStart;
            f.IsClosed = false;
            f.Segments.Add(new QuadraticBezierSegment(segCtrl, endPt, true));
            g.Figures.Add(f);
            g.Freeze();
            return g;
        }

        private bool AnyVisualAnimRunning()
        {
            return _mapAnimActive || _mapSwitchActive || _mapRetractHoldAtOrigin || _mapRippleActive || _mapColorBlendActive ||
                   _mapConnectingPulseActive || _powerOrbitActive || (_powerOrbitOpacity > 0.005) ||
                   _powerPulseActive || _powerDetentActive ||
                   _tabSlideActive || _tabPillSpringActive || _tabTextBlendActive ||
                   _popoverAnimActive || _popoverHoverPillSpringActive ||
                   (_popoverHoverPillVisible && _popoverPillOpacity < 0.99) ||
                   (!_popoverHoverPillVisible && _popoverPillOpacity > 0.01) ||
                   _updateProgAnimActive;
        }

        private void HookMapRendering(bool enable)
        {
            if (enable && !_mapRenderingHooked)
            {
                CompositionTarget.Rendering += OnMapRenderFrame;
                _mapRenderingHooked = true;
            }
            else if (!enable && _mapRenderingHooked)
            {
                CompositionTarget.Rendering -= OnMapRenderFrame;
                _mapRenderingHooked = false;
            }
        }

        private static void ClearPanelGpuCache(UIElement el)
        {
            if (el != null && el.CacheMode != null)
            {
                el.CacheMode = null;
            }
        }

        private static void EnsurePanelGpuCache(UIElement el)
        {
            if (el != null && el.CacheMode == null)
            {
                BitmapCache bc = new BitmapCache();
                bc.RenderAtScale = 1.5;
                bc.SnapsToDevicePixels = false;
                el.CacheMode = bc;
            }
        }

        private void StopMapAnimTimer(bool snapToTarget)
        {
            _mapAnimActive = false;
            _mapSwitchActive = false;
            _mapRetractHoldAtOrigin = false;
            _mapSwitchLaunchOnly = false;
            _mapSwitchSwapped = false;
            _switchRequestedByAction = false;
            _mapRippleActive = false;
            _mapColorBlendActive = false;
            _mapConnectingPulseActive = false;
            _mapPulseHeadU = -1.0;
            _powerOrbitActive = false;
            _powerOrbitOpacity = 0.0;
            _powerPulseActive = false;
            _powerDetentActive = false;
            _tabSlideActive = false;
            _tabPillSpringActive = false;
            _tabTextBlendActive = false;
            _popoverAnimActive = false;
            _popoverHoverPillSpringActive = false;
            _updateProgAnimActive = false;
            HookMapRendering(false);
            if (_powerOrbitCanvas != null) _powerOrbitCanvas.Opacity = 0.0;
            if (_powerPulseRing != null) _powerPulseRing.Opacity = 0.0;
            if (_powerBtnScale != null) { _powerBtnScale.ScaleX = 1.0; _powerBtnScale.ScaleY = 1.0; }
            if (snapToTarget)
            {
                _dispDestLat = _destLat;
                _dispDestLon = _destLon;
                _dispDestCity = _destCity;
                double w = (_mapCanvas != null && _mapCanvas.ActualWidth > 60.0) ? _mapCanvas.ActualWidth : 394.0;
                double h = (_mapCanvas != null && _mapCanvas.ActualHeight > 60.0) ? _mapCanvas.ActualHeight : 170.0;
                ComputeRouteCameraTarget(_originLat, _originLon, _dispDestLat, _dispDestLon, w, h, !_mapTargetShowRoute, out _camCx, out _camCy, out _camLogScale);
                _camInitialized = true;
                _mapCameraZoom = _mapTargetShowRoute ? 1.0 : 0.0;
                _mapArcProgress = _mapTargetShowRoute ? 1.0 : 0.0;
                _mapRippleProgress = 1.0;
                _mapColorCurrent = _mapColorTo;
                RenderRouteMap();

                UIElement[] panels = new UIElement[] { _tabHomePanel, _tabAppsPanel, _tabSettingsPanel };
                TranslateTransform[] txList = new TranslateTransform[] { _tabHomeTranslate, _tabAppsTranslate, _tabSettingsTranslate };
                ScaleTransform[] scList = new ScaleTransform[] { _tabHomeScale, _tabAppsScale, _tabSettingsScale };
                for (int k = 0; k < 3; k++)
                {
                    ClearPanelGpuCache(panels[k]);
                    ResetTabPanelTransform(panels[k], txList[k], scList[k]);
                    if (panels[k] != null)
                    {
                        panels[k].Visibility = (k == _activeTabIndex) ? Visibility.Visible : Visibility.Collapsed;
                    }
                }
                _tabPillX = _tabPillTargetX;
                _tabPillVel = 0.0;
                if (_tabIndicatorTranslate != null) _tabIndicatorTranslate.X = _tabPillX;
                if (_tabIndicatorScale != null) _tabIndicatorScale.ScaleX = 1.0;
                if (_tabHomeTextBrush != null) _tabHomeTextBrush.Color = ColorFromHex((_activeTabIndex == 0) ? "#DEDAD2" : "#6E7278");
                if (_tabAppsTextBrush != null) _tabAppsTextBrush.Color = ColorFromHex((_activeTabIndex == 1) ? "#DEDAD2" : "#6E7278");
                if (_tabSettingsTextBrush != null) _tabSettingsTextBrush.Color = ColorFromHex((_activeTabIndex == 2) ? "#DEDAD2" : "#6E7278");

                if (_popoverVisible && _popoverLayer != null)
                {
                    ClosePopover(false);
                }
            }
        }

        private void StartArcColorTransition(string targetHex, bool animate)
        {
            WpfColor target = ColorFromHex(targetHex);
            if (!animate || !IsWindowActivelyShown())
            {
                _mapColorFrom = target;
                _mapColorTo = target;
                _mapColorCurrent = target;
                _mapColorBlendActive = false;
                return;
            }
            if (_mapColorTo == target && !_mapColorBlendActive) return;
            _mapColorFrom = _mapColorCurrent;
            _mapColorTo = target;
            _mapColorBlendStartStamp = Stopwatch.GetTimestamp();
            _mapColorBlendActive = true;
            HookMapRendering(true);
        }

        private void TriggerPowerPulse(string hex, bool withDetent)
        {
            if (_allowClose || !IsWindowActivelyShown()) return;
            if (_powerPulseBrush != null) _powerPulseBrush.Color = ColorFromHex(hex);
            _powerPulseActive = true;
            _powerPulseStartStamp = Stopwatch.GetTimestamp();
            if (withDetent)
            {
                _powerDetentActive = true;
                _powerDetentStartStamp = _powerPulseStartStamp;
            }
            HookMapRendering(true);
        }

        private void SetPowerOrbitActive(bool active, string hex, bool animate)
        {
            if (!string.IsNullOrEmpty(hex) && _powerOrbitBrush != null)
            {
                _powerOrbitBrush.Color = ColorFromHex(hex);
            }
            _powerOrbitActive = active && animate && IsWindowActivelyShown();
            if (_powerOrbitActive)
            {
                _powerOrbitLastStamp = Stopwatch.GetTimestamp();
                HookMapRendering(true);
            }
            else if (!animate)
            {
                _powerOrbitOpacity = 0.0;
                if (_powerOrbitCanvas != null) _powerOrbitCanvas.Opacity = 0.0;
            }
            else if (_powerOrbitOpacity > 0.005)
            {
                _powerOrbitLastStamp = Stopwatch.GetTimestamp();
                HookMapRendering(true);
            }
        }

        private void TriggerMapRipple(bool onDest)
        {
            if (_allowClose || !IsWindowActivelyShown()) return;
            _mapRippleActive = true;
            _mapRippleOnDest = onDest;
            _mapRippleProgress = 0.0;
            _mapRippleStartStamp = Stopwatch.GetTimestamp();
            HookMapRendering(true);
        }

        private void StartRetractToOriginForSwitch()
        {
            if (!_mapInitialSynced || !IsWindowActivelyShown()) return;
            double w = (_mapCanvas != null && _mapCanvas.ActualWidth > 60.0) ? _mapCanvas.ActualWidth : 394.0;
            double h = (_mapCanvas != null && _mapCanvas.ActualHeight > 60.0) ? _mapCanvas.ActualHeight : 170.0;
            if (!_camInitialized)
            {
                ComputeRouteCameraTarget(_originLat, _originLon, _dispDestLat, _dispDestLon, w, h, !_mapTargetShowRoute, out _camCx, out _camCy, out _camLogScale);
                _camInitialized = true;
            }
            _mapAnimActive = false;
            _mapTargetShowRoute = true;
            _swFromCx = _camCx;
            _swFromCy = _camCy;
            _swFromLogScale = _camLogScale;
            ComputeMidOriginCameraTarget(_originLat, _originLon, _swFromLogScale, _swFromLogScale, w, h, out _swMidCx, out _swMidCy, out _swMidLogScale);

            _mapSwitchFromArc = Math.Max(0.20, _mapArcProgress);
            _mapRetractHoldAtOrigin = true;
            _mapSwitchLaunchOnly = false;
            _mapSwitchSwapped = false;
            _mapSwitchLockRippleFired = false;
            _mapSwitchDurationMs = 560.0;
            _mapSwitchStartStamp = Stopwatch.GetTimestamp();
            _mapSwitchActive = true;
            _mapRippleActive = false;
            _mapRippleProgress = 1.0;
            HookMapRendering(true);
            RenderRouteMap();
        }

        private void StartLaunchFromOriginToDest(double newLat, double newLon, string newCity)
        {
            _destLat = newLat;
            _destLon = newLon;
            _destCity = newCity;
            _dispDestLat = newLat;
            _dispDestLon = newLon;
            _dispDestCity = newCity;

            double w = (_mapCanvas != null && _mapCanvas.ActualWidth > 60.0) ? _mapCanvas.ActualWidth : 394.0;
            double h = (_mapCanvas != null && _mapCanvas.ActualHeight > 60.0) ? _mapCanvas.ActualHeight : 170.0;
            if (!_camInitialized)
            {
                ComputeRouteCameraTarget(_originLat, _originLon, newLat, newLon, w, h, true, out _camCx, out _camCy, out _camLogScale);
                _camInitialized = true;
            }
            _swMidCx = _camCx;
            _swMidCy = _camCy;
            _swMidLogScale = _camLogScale;
            ComputeRouteCameraTarget(_originLat, _originLon, newLat, newLon, w, h, false, out _swToCx, out _swToCy, out _swToLogScale);

            _mapAnimActive = false;
            _mapTargetShowRoute = true;
            _mapRetractHoldAtOrigin = false;
            _mapSwitchLaunchOnly = true;
            _mapSwitchSwapped = true;
            _mapSwitchLockRippleFired = false;
            _mapSwitchDurationMs = 820.0;
            _mapSwitchStartStamp = Stopwatch.GetTimestamp();
            _mapSwitchActive = true;
            _mapArcProgress = 0.0;
            TriggerMapRipple(false);
            HookMapRendering(true);
            RenderRouteMap();
        }

        private void StartDestSwitchTransition(double newLat, double newLon, string newCity)
        {
            _destLat = newLat;
            _destLon = newLon;
            _destCity = newCity;

            double w = (_mapCanvas != null && _mapCanvas.ActualWidth > 60.0) ? _mapCanvas.ActualWidth : 394.0;
            double h = (_mapCanvas != null && _mapCanvas.ActualHeight > 60.0) ? _mapCanvas.ActualHeight : 170.0;
            if (!_camInitialized)
            {
                ComputeRouteCameraTarget(_originLat, _originLon, _dispDestLat, _dispDestLon, w, h, !_mapTargetShowRoute, out _camCx, out _camCy, out _camLogScale);
                _camInitialized = true;
            }

            ComputeRouteCameraTarget(_originLat, _originLon, newLat, newLon, w, h, false, out _swToCx, out _swToCy, out _swToLogScale);

            if (_mapSwitchActive && !_mapSwitchSwapped && !_mapRetractHoldAtOrigin && !_mapSwitchLaunchOnly)
            {
                ComputeMidOriginCameraTarget(_originLat, _originLon, _swFromLogScale, _swToLogScale, w, h, out _swMidCx, out _swMidCy, out _swMidLogScale);
                return;
            }

            _mapAnimActive = false;
            _mapRetractHoldAtOrigin = false;
            _mapSwitchLaunchOnly = false;
            _mapTargetShowRoute = true;
            _swFromCx = _camCx;
            _swFromCy = _camCy;
            _swFromLogScale = _camLogScale;
            ComputeMidOriginCameraTarget(_originLat, _originLon, _swFromLogScale, _swToLogScale, w, h, out _swMidCx, out _swMidCy, out _swMidLogScale);

            _mapSwitchFromArc = Math.Max(0.20, _mapArcProgress);
            _mapSwitchSwapped = false;
            _mapSwitchLockRippleFired = false;
            _mapSwitchDurationMs = 1340.0;
            _mapSwitchStartStamp = Stopwatch.GetTimestamp();
            _mapSwitchActive = true;
            _mapRippleActive = false;
            _mapRippleProgress = 1.0;
            HookMapRendering(true);
            RenderRouteMap();
        }

        private void StartMapCameraTransition(bool showRoute, bool animate, bool triggerLockRipple)
        {
            if (showRoute && (_mapSwitchActive || _mapRetractHoldAtOrigin))
            {
                _mapTargetShowRoute = true;
                if (!AnyVisualAnimRunning()) HookMapRendering(false);
                RenderRouteMap();
                return;
            }

            _mapTargetShowRoute = showRoute;
            _mapSwitchActive = false;
            _mapRetractHoldAtOrigin = false;
            _mapSwitchLaunchOnly = false;
            _mapSwitchSwapped = false;
            _dispDestLat = _destLat;
            _dispDestLon = _destLon;
            _dispDestCity = _destCity;

            double targetZoom = showRoute ? 1.0 : 0.0;
            double targetArc = showRoute ? 1.0 : 0.0;
            double w = (_mapCanvas != null && _mapCanvas.ActualWidth > 60.0) ? _mapCanvas.ActualWidth : 394.0;
            double h = (_mapCanvas != null && _mapCanvas.ActualHeight > 60.0) ? _mapCanvas.ActualHeight : 170.0;
            ComputeRouteCameraTarget(_originLat, _originLon, _dispDestLat, _dispDestLon, w, h, !showRoute, out _camToCx, out _camToCy, out _camToLogScale);

            if (!_mapInitialSynced || !animate || !IsWindowActivelyShown())
            {
                _mapAnimActive = false;
                _mapRippleActive = false;
                _mapRippleProgress = 1.0;
                _mapCameraZoom = targetZoom;
                _mapArcProgress = targetArc;
                _camCx = _camToCx;
                _camCy = _camToCy;
                _camLogScale = _camToLogScale;
                _camInitialized = true;
                _mapInitialSynced = true;
                if (!AnyVisualAnimRunning()) HookMapRendering(false);
                RenderRouteMap();
                return;
            }

            if (_mapAnimActive && _mapAnimExpanding == showRoute)
            {
                RenderRouteMap();
                return;
            }

            if (Math.Abs(_mapCameraZoom - targetZoom) < 0.001 && Math.Abs(_mapArcProgress - targetArc) < 0.001)
            {
                _mapAnimActive = false;
                _mapCameraZoom = targetZoom;
                _mapArcProgress = targetArc;
                _camCx = _camToCx;
                _camCy = _camToCy;
                _camLogScale = _camToLogScale;
                _camInitialized = true;
                if (triggerLockRipple)
                {
                    TriggerMapRipple(true);
                }
                else if (!AnyVisualAnimRunning())
                {
                    HookMapRendering(false);
                }
                RenderRouteMap();
                return;
            }

            if (!_camInitialized)
            {
                ComputeRouteCameraTarget(_originLat, _originLon, _dispDestLat, _dispDestLon, w, h, showRoute, out _camCx, out _camCy, out _camLogScale);
                _camInitialized = true;
            }

            _camFromCx = _camCx;
            _camFromCy = _camCy;
            _camFromLogScale = _camLogScale;
            _mapAnimFromZoom = _mapCameraZoom;
            _mapAnimToZoom = targetZoom;
            _mapAnimFromArc = _mapArcProgress;
            _mapAnimToArc = targetArc;
            _mapAnimExpanding = showRoute;
            _mapAnimDurationMs = showRoute ? 1060.0 : 960.0;
            _mapAnimStartStamp = Stopwatch.GetTimestamp();
            _mapAnimActive = true;
            _mapRippleActive = false;
            _mapRippleProgress = 1.0;
            HookMapRendering(true);
            RenderRouteMap();
        }

        private void OnMapRenderFrame(object sender, EventArgs e)
        {
            if (_allowClose || !IsWindowActivelyShown())
            {
                StopMapAnimTimer(true);
                return;
            }

            long nowStamp = Stopwatch.GetTimestamp();
            double freq = Math.Max(1.0, (double)Stopwatch.Frequency);
            bool mapSwitchFrame = _mapSwitchActive;

            if (_mapSwitchActive)
            {
                double elapsedMs = ((nowStamp - _mapSwitchStartStamp) * 1000.0) / freq;
                if (_mapRetractHoldAtOrigin)
                {
                    double p = Clamp01(elapsedMs / Math.Max(1.0, _mapSwitchDurationMs));
                    _mapArcProgress = Lerp(_mapSwitchFromArc, 0.0, EaseInOutCubic(p));
                    double epCam = EaseInOutQuint(p);
                    _camCx = Lerp(_swFromCx, _swMidCx, epCam);
                    _camCy = Lerp(_swFromCy, _swMidCy, epCam);
                    _camLogScale = Lerp(_swFromLogScale, _swMidLogScale, epCam);
                    _mapCameraZoom = Lerp(1.0, 0.55, epCam);
                    if (p >= 1.0 && !_mapSwitchSwapped)
                    {
                        _mapSwitchSwapped = true;
                        TriggerMapRipple(false);
                    }
                }
                else if (_mapSwitchLaunchOnly)
                {
                    double q = Clamp01(elapsedMs / Math.Max(1.0, _mapSwitchDurationMs));
                    double eqCam = EaseInOutQuint(Clamp01(q / 0.88));
                    double eqArc = EaseInOutCubic(Clamp01((q - 0.04) / 0.88));
                    _camCx = Lerp(_swMidCx, _swToCx, eqCam);
                    _camCy = Lerp(_swMidCy, _swToCy, eqCam);
                    _camLogScale = Lerp(_swMidLogScale, _swToLogScale, eqCam);
                    _mapArcProgress = eqArc;
                    _mapCameraZoom = Lerp(0.55, 1.0, eqCam);
                    if (eqArc >= 0.96 && !_mapSwitchLockRippleFired && _mapVisualMode == "on")
                    {
                        _mapSwitchLockRippleFired = true;
                        TriggerMapRipple(true);
                    }
                    if (q >= 1.0)
                    {
                        _mapSwitchActive = false;
                        _mapSwitchLaunchOnly = false;
                        _mapArcProgress = 1.0;
                        _mapCameraZoom = 1.0;
                        _camCx = _swToCx;
                        _camCy = _swToCy;
                        _camLogScale = _swToLogScale;
                    }
                }
                else
                {
                    const double retractFrac = 0.42;
                    double t = Clamp01(elapsedMs / Math.Max(1.0, _mapSwitchDurationMs));

                    if (t < retractFrac)
                    {
                        double p = Clamp01(t / retractFrac);
                        _mapArcProgress = Lerp(_mapSwitchFromArc, 0.0, EaseInOutCubic(p));
                        double epCam = EaseInOutQuint(p);
                        _camCx = Lerp(_swFromCx, _swMidCx, epCam);
                        _camCy = Lerp(_swFromCy, _swMidCy, epCam);
                        _camLogScale = Lerp(_swFromLogScale, _swMidLogScale, epCam);
                        _mapCameraZoom = Lerp(1.0, 0.55, epCam);
                    }
                    else
                    {
                        if (!_mapSwitchSwapped)
                        {
                            _mapSwitchSwapped = true;
                            _dispDestLat = _destLat;
                            _dispDestLon = _destLon;
                            _dispDestCity = _destCity;
                            TriggerMapRipple(false);
                        }
                        double q = Clamp01((t - retractFrac) / (1.0 - retractFrac));
                        double eqCam = EaseInOutQuint(Clamp01(q / 0.88));
                        double eqArc = EaseInOutCubic(Clamp01((q - 0.05) / 0.86));
                        _camCx = Lerp(_swMidCx, _swToCx, eqCam);
                        _camCy = Lerp(_swMidCy, _swToCy, eqCam);
                        _camLogScale = Lerp(_swMidLogScale, _swToLogScale, eqCam);
                        _mapArcProgress = eqArc;
                        _mapCameraZoom = Lerp(0.55, 1.0, eqCam);
                        if (eqArc >= 0.96 && !_mapSwitchLockRippleFired && _mapVisualMode == "on")
                        {
                            _mapSwitchLockRippleFired = true;
                            TriggerMapRipple(true);
                        }
                    }

                    if (t >= 1.0)
                    {
                        _mapSwitchActive = false;
                        _mapArcProgress = 1.0;
                        _mapCameraZoom = 1.0;
                        _camCx = _swToCx;
                        _camCy = _swToCy;
                        _camLogScale = _swToLogScale;
                    }
                }
            }
            else if (_mapAnimActive)
            {
                double elapsedMs = ((nowStamp - _mapAnimStartStamp) * 1000.0) / freq;
                double t = Clamp01(elapsedMs / Math.Max(1.0, _mapAnimDurationMs));

                if (_mapAnimExpanding)
                {
                    double ez = EaseInOutQuint(Clamp01(t / 0.80));
                    double ea = EaseInOutCubic(Clamp01((t - 0.10) / 0.78));
                    _mapCameraZoom = Lerp(_mapAnimFromZoom, _mapAnimToZoom, ez);
                    _mapArcProgress = Lerp(_mapAnimFromArc, _mapAnimToArc, ea);
                    _camCx = Lerp(_camFromCx, _camToCx, ez);
                    _camCy = Lerp(_camFromCy, _camToCy, ez);
                    _camLogScale = Lerp(_camFromLogScale, _camToLogScale, ez);
                    if (_mapArcProgress >= 0.96 && !_mapRippleActive && _mapAnimToArc > 0.5 && _mapVisualMode == "on")
                    {
                        TriggerMapRipple(true);
                    }
                }
                else
                {
                    double ea = EaseInOutCubic(Clamp01(t / 0.56));
                    double ez = EaseInOutQuint(Clamp01((t - 0.06) / 0.90));
                    _mapArcProgress = Lerp(_mapAnimFromArc, _mapAnimToArc, ea);
                    _mapCameraZoom = Lerp(_mapAnimFromZoom, _mapAnimToZoom, ez);
                    _camCx = Lerp(_camFromCx, _camToCx, ez);
                    _camCy = Lerp(_camFromCy, _camToCy, ez);
                    _camLogScale = Lerp(_camFromLogScale, _camToLogScale, ez);
                    if (t >= 0.76 && !_mapRippleActive && _mapAnimToZoom < 0.5)
                    {
                        TriggerMapRipple(false);
                    }
                }

                if (t >= 1.0)
                {
                    _mapAnimActive = false;
                    _mapCameraZoom = _mapAnimToZoom;
                    _mapArcProgress = _mapAnimToArc;
                    _camCx = _camToCx;
                    _camCy = _camToCy;
                    _camLogScale = _camToLogScale;
                }
            }

            if (_mapRippleActive)
            {
                double rElapsedMs = ((nowStamp - _mapRippleStartStamp) * 1000.0) / freq;
                double rt = Clamp01(rElapsedMs / Math.Max(1.0, _mapRippleDurationMs));
                _mapRippleProgress = rt;
                if (rt >= 1.0)
                {
                    _mapRippleActive = false;
                }
            }

            if (_mapColorBlendActive)
            {
                double cElapsedMs = ((nowStamp - _mapColorBlendStartStamp) * 1000.0) / freq;
                double ct = Clamp01(cElapsedMs / Math.Max(1.0, _mapColorBlendDurationMs));
                _mapColorCurrent = LerpColor(_mapColorFrom, _mapColorTo, EaseOutCubic(ct));
                if (ct >= 1.0)
                {
                    _mapColorCurrent = _mapColorTo;
                    _mapColorBlendActive = false;
                }
            }

            if (_mapConnectingPulseActive && !_mapAnimActive && _mapArcProgress > 0.95)
            {
                double pElapsedMs = ((nowStamp - _mapPulseStartStamp) * 1000.0) / freq;
                double phase = (pElapsedMs % 1350.0) / 1350.0;
                _mapPulseHeadU = EaseInOutCubic(phase);
            }
            else
            {
                _mapPulseHeadU = -1.0;
            }

            if (_powerOrbitActive || _powerOrbitOpacity > 0.005)
            {
                double dtSec = Math.Min(0.05, Math.Max(0.0, (nowStamp - _powerOrbitLastStamp) / freq));
                _powerOrbitLastStamp = nowStamp;
                _powerOrbitAngle = (_powerOrbitAngle + dtSec * 175.0) % 360.0;
                double targetOp = _powerOrbitActive ? 0.90 : 0.0;
                double step = Math.Min(1.0, dtSec * 7.5);
                _powerOrbitOpacity = Lerp(_powerOrbitOpacity, targetOp, step);
                if (!_powerOrbitActive && _powerOrbitOpacity < 0.01)
                {
                    _powerOrbitOpacity = 0.0;
                }
                if (_powerOrbitRotate != null) _powerOrbitRotate.Angle = _powerOrbitAngle;
                if (_powerOrbitCanvas != null) _powerOrbitCanvas.Opacity = _powerOrbitOpacity;
            }

            if (_powerPulseActive && _powerPulseRing != null && _powerPulseScale != null)
            {
                double pElapsed = ((nowStamp - _powerPulseStartStamp) * 1000.0) / freq;
                double pt = Clamp01(pElapsed / Math.Max(1.0, _powerPulseDurationMs));
                double pe = EaseOutQuint(pt);
                double pScale = Lerp(1.0, 1.66, pe);
                _powerPulseScale.ScaleX = pScale;
                _powerPulseScale.ScaleY = pScale;
                _powerPulseRing.Opacity = 0.62 * (1.0 - pt) * (1.0 - pt);
                if (pt >= 1.0)
                {
                    _powerPulseActive = false;
                    _powerPulseRing.Opacity = 0.0;
                }
            }

            if (_powerDetentActive && _powerBtnScale != null)
            {
                double dElapsed = ((nowStamp - _powerDetentStartStamp) * 1000.0) / freq;
                double dt = Clamp01(dElapsed / 340.0);
                double bump = 1.0 + 0.055 * Math.Sin(dt * Math.PI) * (1.0 - 0.35 * dt);
                _powerBtnScale.ScaleX = bump;
                _powerBtnScale.ScaleY = bump;
                if (dt >= 1.0)
                {
                    _powerDetentActive = false;
                    _powerBtnScale.ScaleX = 1.0;
                    _powerBtnScale.ScaleY = 1.0;
                }
            }

            if (_mapAnimActive || _mapSwitchActive || mapSwitchFrame || _mapRippleActive || _mapColorBlendActive || _mapConnectingPulseActive || _powerOrbitActive || _powerOrbitOpacity > 0.005)
            {
                RenderRouteMap();
            }

            double uiDt = Math.Min(0.032, Math.Max(0.001, (nowStamp - _uiAnimLastStamp) / freq));
            _uiAnimLastStamp = nowStamp;

            if (_tabSlideActive)
            {
                double tElapsed = ((nowStamp - _tabSlideStartStamp) * 1000.0) / freq;
                double tt = Clamp01(tElapsed / Math.Max(1.0, _tabSlideDurationMs));
                double eq = EaseOutQuint(tt);
                double fadeOut = 1.0 - EaseOutCubic(Clamp01(tt / 0.46));
                double fadeIn = EaseOutCubic(Clamp01((tt - 0.08) / 0.72));

                UIElement[] panels = new UIElement[] { _tabHomePanel, _tabAppsPanel, _tabSettingsPanel };
                TranslateTransform[] txList = new TranslateTransform[] { _tabHomeTranslate, _tabAppsTranslate, _tabSettingsTranslate };
                ScaleTransform[] scList = new ScaleTransform[] { _tabHomeScale, _tabAppsScale, _tabSettingsScale };

                if (_tabSlideFromIdx >= 0 && _tabSlideFromIdx <= 2 && _tabSlideFromIdx != _tabSlideToIdx)
                {
                    UIElement outP = panels[_tabSlideFromIdx];
                    TranslateTransform outTx = txList[_tabSlideFromIdx];
                    ScaleTransform outSc = scList[_tabSlideFromIdx];
                    if (outP != null) outP.Opacity = fadeOut;
                    if (outTx != null) outTx.X = Lerp(0.0, -56.0 * _tabSlideDir, eq);
                    if (outSc != null) { double s = Lerp(1.0, 0.986, eq); outSc.ScaleX = s; outSc.ScaleY = s; }
                }

                if (_tabSlideToIdx >= 0 && _tabSlideToIdx <= 2)
                {
                    UIElement inP = panels[_tabSlideToIdx];
                    TranslateTransform inTx = txList[_tabSlideToIdx];
                    ScaleTransform inSc = scList[_tabSlideToIdx];
                    if (inP != null) inP.Opacity = fadeIn;
                    if (inTx != null) inTx.X = Lerp(52.0 * _tabSlideDir, 0.0, eq);
                    if (inSc != null) { double s = Lerp(0.986, 1.0, eq); inSc.ScaleX = s; inSc.ScaleY = s; }

                    if (_tabSlideToIdx == 1 && _appsListStack != null)
                    {
                        int rCount = 0;
                        for (int ci = 0; ci < _appsListStack.Children.Count && rCount < 8; ci++)
                        {
                            Border rWrap = _appsListStack.Children[ci] as Border;
                            if (rWrap == null || rWrap.Height == 1.0) continue;
                            TranslateTransform rtx = rWrap.RenderTransform as TranslateTransform;
                            double rowStart = rCount * 0.045;
                            double rt = Clamp01((tt - rowStart) / Math.Max(0.25, 0.85 - rowStart));
                            double req = EaseOutQuint(rt);
                            rWrap.Opacity = Lerp(0.20, 1.0, req);
                            if (rtx != null) rtx.Y = Lerp(10.0, 0.0, req);
                            rCount++;
                        }
                    }
                }

                if (tt >= 1.0)
                {
                    _tabSlideActive = false;
                    if (_tabSlideFromIdx >= 0 && _tabSlideFromIdx <= 2 && _tabSlideFromIdx != _tabSlideToIdx && panels[_tabSlideFromIdx] != null)
                    {
                        ClearPanelGpuCache(panels[_tabSlideFromIdx]);
                        ResetTabPanelTransform(panels[_tabSlideFromIdx], txList[_tabSlideFromIdx], scList[_tabSlideFromIdx]);
                        panels[_tabSlideFromIdx].Visibility = Visibility.Collapsed;
                    }
                    if (_tabSlideToIdx >= 0 && _tabSlideToIdx <= 2)
                    {
                        ClearPanelGpuCache(panels[_tabSlideToIdx]);
                        ResetTabPanelTransform(panels[_tabSlideToIdx], txList[_tabSlideToIdx], scList[_tabSlideToIdx]);
                        if (_tabSlideToIdx == 1 && _appsListStack != null)
                        {
                            for (int ci = 0; ci < _appsListStack.Children.Count; ci++)
                            {
                                Border rWrap = _appsListStack.Children[ci] as Border;
                                if (rWrap == null || rWrap.Height == 1.0) continue;
                                rWrap.Opacity = 1.0;
                                TranslateTransform rtx = rWrap.RenderTransform as TranslateTransform;
                                if (rtx != null) rtx.Y = 0.0;
                            }
                        }
                    }
                }
            }

            if (_tabPillSpringActive && _tabIndicatorTranslate != null)
            {
                double remDt = uiDt;
                while (remDt > 0.0001)
                {
                    double stepDt = Math.Min(0.012, remDt);
                    double force = 470.0 * (_tabPillTargetX - _tabPillX) - 34.0 * _tabPillVel;
                    _tabPillVel += force * stepDt;
                    _tabPillX += _tabPillVel * stepDt;
                    remDt -= stepDt;
                }
                _tabIndicatorTranslate.X = _tabPillX;
                if (_tabIndicatorScale != null)
                {
                    double stretch = 1.0 + Math.Min(0.085, Math.Abs(_tabPillVel) * 0.00018);
                    _tabIndicatorScale.ScaleX = stretch;
                }
                if (Math.Abs(_tabPillTargetX - _tabPillX) < 0.12 && Math.Abs(_tabPillVel) < 1.2)
                {
                    _tabPillX = _tabPillTargetX;
                    _tabPillVel = 0.0;
                    _tabIndicatorTranslate.X = _tabPillTargetX;
                    if (_tabIndicatorScale != null) _tabIndicatorScale.ScaleX = 1.0;
                    _tabPillSpringActive = false;
                }
            }

            if (_tabTextBlendActive)
            {
                double bElapsed = ((nowStamp - _tabTextBlendStartStamp) * 1000.0) / freq;
                double bt = Clamp01(bElapsed / 240.0);
                double be = EaseOutCubic(bt);
                WpfColor activeC = ColorFromHex("#DEDAD2");
                WpfColor inactiveC = ColorFromHex("#6E7278");
                if (_tabHomeTextBrush != null) _tabHomeTextBrush.Color = LerpColor(inactiveC, activeC, (_activeTabIndex == 0) ? be : (1.0 - be));
                if (_tabAppsTextBrush != null) _tabAppsTextBrush.Color = LerpColor(inactiveC, activeC, (_activeTabIndex == 1) ? be : (1.0 - be));
                if (_tabSettingsTextBrush != null) _tabSettingsTextBrush.Color = LerpColor(inactiveC, activeC, (_activeTabIndex == 2) ? be : (1.0 - be));
                if (bt >= 1.0)
                {
                    if (_tabHomeTextBrush != null) _tabHomeTextBrush.Color = (_activeTabIndex == 0) ? activeC : inactiveC;
                    if (_tabAppsTextBrush != null) _tabAppsTextBrush.Color = (_activeTabIndex == 1) ? activeC : inactiveC;
                    if (_tabSettingsTextBrush != null) _tabSettingsTextBrush.Color = (_activeTabIndex == 2) ? activeC : inactiveC;
                    _tabTextBlendActive = false;
                }
            }

            if (_popoverAnimActive && _popoverLayer != null && _popoverCard != null)
            {
                double pElapsed = ((nowStamp - _popoverAnimStartStamp) * 1000.0) / freq;
                double durMs = _popoverAnimatingOpen ? 270.0 : 175.0;
                double pt = Clamp01(pElapsed / durMs);
                double pe = _popoverAnimatingOpen ? EaseOutQuint(pt) : EaseOutCubic(pt);
                double slideOffset = _popoverOpensUpward ? 12.0 : -12.0;

                if (_popoverAnimatingOpen)
                {
                    if (_popoverBackdrop != null) _popoverBackdrop.Opacity = EaseOutCubic(Clamp01(pt / 0.72));
                    _popoverCard.Opacity = EaseOutCubic(Clamp01(pt / 0.65));
                    if (_popoverScale != null) { double s = Lerp(0.93, 1.0, pe); _popoverScale.ScaleX = s; _popoverScale.ScaleY = s; }
                    if (_popoverTranslate != null) _popoverTranslate.Y = Lerp(slideOffset, 0.0, pe);
                }
                else
                {
                    if (_popoverBackdrop != null) _popoverBackdrop.Opacity = 1.0 - pe;
                    _popoverCard.Opacity = 1.0 - pe;
                    if (_popoverScale != null) { double s = Lerp(1.0, 0.94, pe); _popoverScale.ScaleX = s; _popoverScale.ScaleY = s; }
                    if (_popoverTranslate != null) _popoverTranslate.Y = Lerp(0.0, slideOffset * 0.65, pe);
                }

                if (pt >= 1.0)
                {
                    _popoverAnimActive = false;
                    ClearPanelGpuCache(_popoverCard);
                    if (!_popoverAnimatingOpen)
                    {
                        _popoverLayer.Visibility = Visibility.Collapsed;
                        _popoverVisible = false;
                        if (_popoverItemsHost != null) _popoverItemsHost.Children.Clear();
                    }
                }
            }

            if (_popoverVisible && (_popoverHoverPillSpringActive ||
                (_popoverHoverPillVisible && _popoverPillOpacity < 0.99) ||
                (!_popoverHoverPillVisible && _popoverPillOpacity > 0.01)))
            {
                double targetOp = _popoverHoverPillVisible ? 1.0 : 0.0;
                double opStep = Math.Min(1.0, uiDt * 14.0);
                _popoverPillOpacity = Lerp(_popoverPillOpacity, targetOp, opStep);
                if (Math.Abs(_popoverPillOpacity - targetOp) < 0.01) _popoverPillOpacity = targetOp;

                double remDt = uiDt;
                while (remDt > 0.0001)
                {
                    double stepDt = Math.Min(0.012, remDt);
                    double force = 560.0 * (_popoverPillTargetY - _popoverPillY) - 36.0 * _popoverPillVel;
                    _popoverPillVel += force * stepDt;
                    _popoverPillY += _popoverPillVel * stepDt;
                    remDt -= stepDt;
                }
                if (_popoverHoverPill != null) _popoverHoverPill.Opacity = _popoverPillOpacity;
                if (_popoverPillTranslate != null) _popoverPillTranslate.Y = _popoverPillY;
                if (Math.Abs(_popoverPillTargetY - _popoverPillY) < 0.12 && Math.Abs(_popoverPillVel) < 1.5)
                {
                    _popoverPillY = _popoverPillTargetY;
                    _popoverPillVel = 0.0;
                    if (_popoverPillTranslate != null) _popoverPillTranslate.Y = _popoverPillTargetY;
                    _popoverHoverPillSpringActive = false;
                }
            }

            if (_updateProgAnimActive && _updateProgFillScale != null)
            {
                double diff = _updateProgTarget - _updateProgCurrent;
                double step = Math.Min(1.0, uiDt * 10.5);
                _updateProgCurrent += diff * step;
                if (Math.Abs(diff) < 0.15)
                {
                    _updateProgCurrent = _updateProgTarget;
                    _updateProgAnimActive = false;
                }
                _updateProgFillScale.ScaleX = Clamp01(_updateProgCurrent / 100.0);
                if (_updateProgressPctText != null)
                {
                    _updateProgressPctText.Text = Math.Round(_updateProgCurrent) + "%";
                }
            }

            if (!AnyVisualAnimRunning())
            {
                HookMapRendering(false);
            }
        }

        private static void FitMercatorBoundsAspect(ref double minLon, ref double maxLon, ref double minMercY, ref double maxMercY, double w, double h)
        {
            double lonSpan = maxLon - minLon;
            double mercSpan = maxMercY - minMercY;
            double targetRatio = w / Math.Max(1.0, h);
            double currentRatio = (lonSpan * Math.PI / 180.0) / Math.Max(0.001, mercSpan);
            if (currentRatio < targetRatio)
            {
                double desiredLonSpan = (mercSpan * targetRatio) * 180.0 / Math.PI;
                double cLon = (minLon + maxLon) * 0.5;
                minLon = cLon - desiredLonSpan * 0.5;
                maxLon = cLon + desiredLonSpan * 0.5;
            }
            else if (currentRatio > targetRatio)
            {
                double desiredMercSpan = (lonSpan * Math.PI / 180.0) / targetRatio;
                double cMerc = (minMercY + maxMercY) * 0.5;
                minMercY = cMerc - desiredMercSpan * 0.5;
                maxMercY = cMerc + desiredMercSpan * 0.5;
            }
        }

        private static System.Windows.Point GeoToCanonicalWorld(double lat, double lon)
        {
            double x = ((lon + 180.0) / 360.0) * MapWorldWidth;
            double m = MercatorY(lat);
            double y = (1.0 - ((m - MapWorldMinMercY) / Math.Max(0.001, MapWorldMaxMercY - MapWorldMinMercY))) * MapWorldHeight;
            return new System.Windows.Point(x, y);
        }

        private static void ComputeRouteCameraTarget(double origLat, double origLon, double destLat, double destLon, double viewW, double viewH, bool zoomedInOrigin, out double outCx, out double outCy, out double outLogScale)
        {
            double w = Math.Max(60.0, viewW);
            double h = Math.Max(60.0, viewH);
            if (zoomedInOrigin)
            {
                double scale = w / ((16.0 / 360.0) * MapWorldWidth);
                System.Windows.Point op = GeoToCanonicalWorld(origLat, origLon);
                outCx = op.X;
                outCy = op.Y + (h * 0.06) / scale;
                outLogScale = Math.Log(Math.Max(0.05, scale));
                return;
            }

            bool isEuropeView = (origLon >= -12.0 && origLon <= 58.0 && origLat >= 35.0 && origLat <= 71.0 &&
                                 destLon >= -12.0 && destLon <= 58.0 && destLat >= 35.0 && destLat <= 71.0);
            double ovMinLon;
            double ovMaxLon;
            double ovMinLat;
            double ovMaxLat;
            if (isEuropeView)
            {
                ovMinLon = 3.0;
                ovMaxLon = 55.0;
                ovMinLat = 40.5;
                ovMaxLat = 67.5;

                double loLon = Math.Min(origLon, destLon) - 8.0;
                double hiLon = Math.Max(origLon, destLon) + 8.0;
                double loLat = Math.Min(origLat, destLat) - 5.5;
                double hiLat = Math.Max(origLat, destLat) + 5.5;

                if (loLon < ovMinLon) ovMinLon = Math.Max(-18.0, loLon);
                if (hiLon > ovMaxLon) ovMaxLon = Math.Min(75.0, hiLon);
                if (loLat < ovMinLat) ovMinLat = Math.Max(30.0, loLat);
                if (hiLat > ovMaxLat) ovMaxLat = Math.Min(75.0, hiLat);
            }
            else
            {
                double rawMinLon = Math.Min(origLon, destLon);
                double rawMaxLon = Math.Max(origLon, destLon);
                double rawMinLat = Math.Min(origLat, destLat);
                double rawMaxLat = Math.Max(origLat, destLat);
                double lonSpan = Math.Max(22.0, rawMaxLon - rawMinLon);
                double latSpan = Math.Max(14.0, rawMaxLat - rawMinLat);
                double lonPad = Math.Max(14.0, lonSpan * 0.28);
                double latPadBot = Math.Max(12.0, latSpan * 0.34);
                double latPadTop = Math.Max(10.0, latSpan * 0.28);

                ovMinLon = Math.Max(-176.0, rawMinLon - lonPad);
                ovMaxLon = Math.Min(176.0, rawMaxLon + lonPad);
                ovMinLat = Math.Max(-58.0, rawMinLat - latPadBot);
                ovMaxLat = Math.Min(78.0, rawMaxLat + latPadTop);
            }

            System.Windows.Point pBL = GeoToCanonicalWorld(ovMinLat, ovMinLon);
            System.Windows.Point pTR = GeoToCanonicalWorld(ovMaxLat, ovMaxLon);
            double boxW = Math.Max(1.0, Math.Abs(pTR.X - pBL.X));
            double boxH = Math.Max(1.0, Math.Abs(pBL.Y - pTR.Y));
            double fitScale = Math.Min(w / boxW, h / boxH);
            outCx = (pBL.X + pTR.X) * 0.5;
            outCy = (pBL.Y + pTR.Y) * 0.5;
            outLogScale = Math.Log(Math.Max(0.05, fitScale));
        }

        private static void ComputeMidOriginCameraTarget(double origLat, double origLon, double fromLogScale, double toLogScale, double viewW, double viewH, out double outCx, out double outCy, out double outLogScale)
        {
            double w = Math.Max(60.0, viewW);
            double h = Math.Max(60.0, viewH);
            double breatheCap = Math.Log(w / ((24.0 / 360.0) * MapWorldWidth));
            double maxInCap = Math.Log(w / ((18.0 / 360.0) * MapWorldWidth));
            double minOutFloor = Math.Min(fromLogScale, toLogScale) - 0.10;
            double desiredLog = Math.Min(Math.Max(fromLogScale, toLogScale) + 0.30, breatheCap);
            outLogScale = Math.Max(minOutFloor, Math.Min(maxInCap, desiredLog));
            double midScale = Math.Exp(outLogScale);
            System.Windows.Point op = GeoToCanonicalWorld(origLat, origLon);
            outCx = op.X;
            outCy = op.Y + (h * 0.04) / Math.Max(0.05, midScale);
        }

        public void SetPreviewRouteGeo(double origLat, double origLon, string origCity, double destLat, double destLon, string destCity)
        {
            _originLat = origLat;
            _originLon = origLon;
            _originCity = origCity ?? "";
            _destLat = destLat;
            _destLon = destLon;
            _destCity = destCity ?? "";
            _dispDestLat = _destLat;
            _dispDestLon = _destLon;
            _dispDestCity = _destCity;
            _hasOriginGeo = true;
            _mapTargetShowRoute = true;
            _mapSwitchActive = false;
            _mapVisualMode = "on";
            _mapCameraZoom = 1.0;
            _mapArcProgress = 1.0;
            double w = (_mapCanvas != null && _mapCanvas.ActualWidth > 60.0) ? _mapCanvas.ActualWidth : 394.0;
            double h = (_mapCanvas != null && _mapCanvas.ActualHeight > 60.0) ? _mapCanvas.ActualHeight : 170.0;
            ComputeRouteCameraTarget(_originLat, _originLon, _dispDestLat, _dispDestLon, w, h, false, out _camCx, out _camCy, out _camLogScale);
            _camInitialized = true;
            RenderRouteMap();
        }

        public void SetPreviewSwitchFrame(double origLat, double origLon, string origCity, double oldLat, double oldLon, string oldCity, double newLat, double newLon, string newCity, double normT)
        {
            _originLat = origLat;
            _originLon = origLon;
            _originCity = origCity ?? "";
            _destLat = newLat;
            _destLon = newLon;
            _destCity = newCity ?? "";
            _hasOriginGeo = true;
            _mapTargetShowRoute = true;
            _mapVisualMode = "on";

            double w = (_mapCanvas != null && _mapCanvas.ActualWidth > 60.0) ? _mapCanvas.ActualWidth : 394.0;
            double h = (_mapCanvas != null && _mapCanvas.ActualHeight > 60.0) ? _mapCanvas.ActualHeight : 170.0;
            double fCx, fCy, fLs, tCx, tCy, tLs, mCx, mCy, mLs;
            ComputeRouteCameraTarget(origLat, origLon, oldLat, oldLon, w, h, false, out fCx, out fCy, out fLs);
            ComputeRouteCameraTarget(origLat, origLon, newLat, newLon, w, h, false, out tCx, out tCy, out tLs);
            ComputeMidOriginCameraTarget(origLat, origLon, fLs, tLs, w, h, out mCx, out mCy, out mLs);

            const double retractFrac = 0.42;
            double t = Clamp01(normT);
            _mapRippleActive = false;
            _mapRippleProgress = 1.0;
            _mapSwitchActive = (t < 1.0);
            _mapSwitchSwapped = (t >= retractFrac);

            if (t < retractFrac)
            {
                _dispDestLat = oldLat;
                _dispDestLon = oldLon;
                _dispDestCity = oldCity ?? "";
                double p = Clamp01(t / retractFrac);
                _mapArcProgress = Lerp(1.0, 0.0, EaseInOutCubic(p));
                double epCam = EaseInOutQuint(p);
                _camCx = Lerp(fCx, mCx, epCam);
                _camCy = Lerp(fCy, mCy, epCam);
                _camLogScale = Lerp(fLs, mLs, epCam);
                _mapCameraZoom = Lerp(1.0, 0.55, epCam);
            }
            else
            {
                _dispDestLat = newLat;
                _dispDestLon = newLon;
                _dispDestCity = newCity ?? "";
                double q = Clamp01((t - retractFrac) / (1.0 - retractFrac));
                double eqCam = EaseInOutQuint(Clamp01(q / 0.88));
                double eqArc = EaseInOutCubic(Clamp01((q - 0.05) / 0.86));
                _camCx = Lerp(mCx, tCx, eqCam);
                _camCy = Lerp(mCy, tCy, eqCam);
                _camLogScale = Lerp(mLs, tLs, eqCam);
                _mapArcProgress = eqArc;
                _mapCameraZoom = Lerp(0.55, 1.0, eqCam);
                if (t < 0.56)
                {
                    _mapRippleActive = true;
                    _mapRippleOnDest = false;
                    _mapRippleProgress = 0.25 + (t - retractFrac) * 2.5;
                }
            }
            _camInitialized = true;
            RenderRouteMap();
        }

        private void EnsureMapWorldGeometry(double w, double h)
        {
            _ovW = w;
            _ovH = h;
            if (_mapCanonicalBuilt)
            {
                return;
            }

            if (_mapWorldLayer != null)
            {
                _mapWorldLayer.Width = MapWorldWidth;
                _mapWorldLayer.Height = MapWorldHeight;
            }

            if (_mapGridPath != null)
            {
                StreamGeometry gridGeom = new StreamGeometry();
                using (StreamGeometryContext ctx = gridGeom.Open())
                {
                    for (double gLon = -170.0; gLon <= 170.0; gLon += 10.0)
                    {
                        double gx = ((gLon + 180.0) / 360.0) * MapWorldWidth;
                        ctx.BeginFigure(new System.Windows.Point(gx, 0.0), false, false);
                        ctx.LineTo(new System.Windows.Point(gx, MapWorldHeight), true, false);
                    }
                    for (double gLat = -50.0; gLat <= 75.0; gLat += 10.0)
                    {
                        System.Windows.Point gp = GeoToCanonicalWorld(gLat, 0.0);
                        if (gp.Y <= 1.0 || gp.Y >= MapWorldHeight - 1.0) continue;
                        ctx.BeginFigure(new System.Windows.Point(0.0, gp.Y), false, false);
                        ctx.LineTo(new System.Windows.Point(MapWorldWidth, gp.Y), true, false);
                    }
                }
                gridGeom.Freeze();
                _mapGridPath.Data = gridGeom;
            }

            if (_mapLandPath != null)
            {
                StreamGeometry landGeom = new StreamGeometry();
                using (StreamGeometryContext ctx = landGeom.Open())
                {
                    for (int r = 0; r < _coastLandRings.Length; r++)
                    {
                        double[,] ring = _coastLandRings[r];
                        int n = ring.GetLength(0);
                        if (n < 3) continue;
                        ctx.BeginFigure(GeoToCanonicalWorld(ring[0, 0], ring[0, 1]), true, true);
                        for (int i = 1; i < n; i++)
                        {
                            ctx.LineTo(GeoToCanonicalWorld(ring[i, 0], ring[i, 1]), true, false);
                        }
                    }
                }
                landGeom.Freeze();
                _mapLandPath.Data = landGeom;
            }

            if (_mapSeaCutoutPath != null)
            {
                StreamGeometry seaGeom = new StreamGeometry();
                using (StreamGeometryContext ctx = seaGeom.Open())
                {
                    for (int r = 0; r < _seaCutoutRings.Length; r++)
                    {
                        double[,] ring = _seaCutoutRings[r];
                        int n = ring.GetLength(0);
                        if (n < 3) continue;
                        ctx.BeginFigure(GeoToCanonicalWorld(ring[0, 0], ring[0, 1]), true, true);
                        for (int i = 1; i < n; i++)
                        {
                            ctx.LineTo(GeoToCanonicalWorld(ring[i, 0], ring[i, 1]), true, false);
                        }
                    }
                }
                seaGeom.Freeze();
                _mapSeaCutoutPath.Data = seaGeom;
            }

            _mapCanonicalBuilt = true;
        }

        private void RenderRouteMap()
        {
            if (_mapCanvas == null) return;
            double w = _mapCanvas.ActualWidth;
            double h = _mapCanvas.ActualHeight;
            if (w < 60.0) w = 394.0;
            if (h < 60.0) h = 170.0;

            EnsureMapWorldGeometry(w, h);

            if (!_camInitialized)
            {
                ComputeRouteCameraTarget(_originLat, _originLon, _dispDestLat, _dispDestLon, w, h, !_mapTargetShowRoute, out _camCx, out _camCy, out _camLogScale);
                _camInitialized = true;
            }

            double z = Clamp01(_mapCameraZoom);
            double scale = Math.Exp(_camLogScale);
            double tx = w * 0.50 - _camCx * scale;
            double ty = h * 0.50 - _camCy * scale;

            if (_mapWorldScale != null)
            {
                _mapWorldScale.ScaleX = scale;
                _mapWorldScale.ScaleY = scale;
            }
            if (_mapWorldTranslate != null)
            {
                _mapWorldTranslate.X = tx;
                _mapWorldTranslate.Y = ty;
            }

            double strokeComp = Math.Max(0.18, Math.Min(4.5, scale));
            if (_mapLandPath != null) _mapLandPath.StrokeThickness = 0.85 / strokeComp;
            if (_mapSeaCutoutPath != null) _mapSeaCutoutPath.StrokeThickness = 0.85 / strokeComp;
            if (_mapGridPath != null) _mapGridPath.StrokeThickness = 0.55 / strokeComp;

            System.Windows.Point wOrig = GeoToCanonicalWorld(_originLat, _originLon);
            System.Windows.Point wDest = GeoToCanonicalWorld(_dispDestLat, _dispDestLon);
            System.Windows.Point pOrig = new System.Windows.Point(wOrig.X * scale + tx, wOrig.Y * scale + ty);
            System.Windows.Point pDest = new System.Windows.Point(wDest.X * scale + tx, wDest.Y * scale + ty);

            double dx = pDest.X - pOrig.X;
            double dy = pDest.Y - pOrig.Y;
            double dist = Math.Sqrt(dx * dx + dy * dy);
            double lift = Math.Max(16.0, Math.Min(42.0, dist * 0.24));
            double nx = -dy;
            double ny = dx;
            double nLen = Math.Sqrt(nx * nx + ny * ny);
            if (nLen > 0.001)
            {
                nx /= nLen;
                ny /= nLen;
                if (ny > 0) { nx = -nx; ny = -ny; }
            }
            else
            {
                nx = 0; ny = -1;
            }
            System.Windows.Point ctrl = new System.Windows.Point(
                (pOrig.X + pDest.X) * 0.5 + nx * lift,
                (pOrig.Y + pDest.Y) * 0.5 + ny * lift);
            ctrl.Y = Math.Max(8.0, ctrl.Y);

            bool isOn = (_mapVisualMode == "on");
            bool isTrans = (_mapVisualMode == "transition" || _mapVisualMode == "starting");
            double arcU = Clamp01(_mapArcProgress);

            if (_mapArcBrush != null) _mapArcBrush.Color = _mapColorCurrent;
            if (_mapArcGlowBrush != null) _mapArcGlowBrush.Color = WpfColor.FromArgb(42, _mapColorCurrent.R, _mapColorCurrent.G, _mapColorCurrent.B);
            WpfColor headCol = LerpColor(_mapColorCurrent, ColorFromHex("#EFECE4"), isOn ? 0.52 : 0.40);
            if (_mapArcHeadBrush != null) _mapArcHeadBrush.Color = headCol;

            if (arcU > 0.005)
            {
                System.Windows.Point pCur;
                Geometry arcGeom = BuildQuadSubArcGeometry(pOrig, ctrl, pDest, 0.0, arcU, out pCur);

                if (_mapArcPath != null)
                {
                    _mapArcPath.Data = arcGeom;
                    _mapArcPath.Visibility = Visibility.Visible;
                    _mapArcPath.StrokeThickness = isOn ? 1.85 : 1.50;
                    _mapArcPath.StrokeDashArray = null;
                    _mapArcPath.Opacity = isOn ? 1.0 : (isTrans ? 0.90 : 0.72);
                }
                if (_mapArcGlowPath != null)
                {
                    _mapArcGlowPath.Data = arcGeom;
                    _mapArcGlowPath.Visibility = Visibility.Visible;
                    _mapArcGlowPath.Opacity = arcU * (isOn ? 1.0 : 0.65);
                }

                bool travelingPulse = (_mapPulseHeadU >= 0.0);
                double cometU1 = travelingPulse ? Clamp01(_mapPulseHeadU) : arcU;
                double cometSpan = travelingPulse ? 0.22 : 0.16;
                double cometU0 = Math.Max(0.0, cometU1 - cometSpan);
                double tipAlpha = travelingPulse
                    ? Clamp01(Math.Min(cometU1 / 0.12, (1.0 - cometU1) / 0.14))
                    : Clamp01(Math.Min(arcU / 0.10, (1.0 - arcU) / 0.12));

                if (cometU1 > 0.02 && tipAlpha > 0.01)
                {
                    System.Windows.Point cometTip;
                    Geometry headGeom = BuildQuadSubArcGeometry(pOrig, ctrl, pDest, cometU0, cometU1, out cometTip);
                    if (_mapArcHeadPath != null)
                    {
                        _mapArcHeadPath.Data = headGeom;
                        _mapArcHeadPath.Visibility = Visibility.Visible;
                        _mapArcHeadPath.Opacity = tipAlpha * (travelingPulse ? 0.85 : 0.95);
                    }
                    if (_mapArcTipHalo != null && _txArcTipHalo != null && _scArcTipHalo != null)
                    {
                        _mapArcTipHalo.Fill = isOn ? (WpfBrush)_mapTipGlowSage : (isTrans ? (WpfBrush)_mapTipGlowSand : (WpfBrush)_mapTipGlowAsh);
                        _mapArcTipHalo.Opacity = tipAlpha;
                        double haloSc = 0.85 + 0.25 * tipAlpha;
                        _scArcTipHalo.ScaleX = haloSc;
                        _scArcTipHalo.ScaleY = haloSc;
                        _txArcTipHalo.X = cometTip.X - 11.0;
                        _txArcTipHalo.Y = cometTip.Y - 11.0;
                    }
                    if (_mapArcTipDot != null && _txArcTipDot != null && _scArcTipDot != null)
                    {
                        if (_mapArcTipCoreBrush != null) _mapArcTipCoreBrush.Color = headCol;
                        _mapArcTipDot.Opacity = tipAlpha;
                        double dotSc = 0.85 + 0.25 * tipAlpha;
                        _scArcTipDot.ScaleX = dotSc;
                        _scArcTipDot.ScaleY = dotSc;
                        _txArcTipDot.X = cometTip.X - 2.6;
                        _txArcTipDot.Y = cometTip.Y - 2.6;
                    }
                }
                else
                {
                    if (_mapArcHeadPath != null) _mapArcHeadPath.Visibility = Visibility.Collapsed;
                    if (_mapArcTipHalo != null) _mapArcTipHalo.Opacity = 0.0;
                    if (_mapArcTipDot != null) _mapArcTipDot.Opacity = 0.0;
                }
            }
            else
            {
                if (_mapArcPath != null) _mapArcPath.Visibility = Visibility.Collapsed;
                if (_mapArcGlowPath != null) _mapArcGlowPath.Visibility = Visibility.Collapsed;
                if (_mapArcHeadPath != null) _mapArcHeadPath.Visibility = Visibility.Collapsed;
                if (_mapArcTipHalo != null) _mapArcTipHalo.Opacity = 0.0;
                if (_mapArcTipDot != null) _mapArcTipDot.Opacity = 0.0;
            }

            if (_mapOriginHalo != null && _txOriginHalo != null && _scOriginHalo != null)
            {
                double haloAlpha = Clamp01(1.0 - z * 1.45);
                double origSc = 0.82 + 0.26 * (1.0 - z);
                _mapOriginHalo.Opacity = haloAlpha;
                _scOriginHalo.ScaleX = origSc;
                _scOriginHalo.ScaleY = origSc;
                _txOriginHalo.X = pOrig.X - 8.5;
                _txOriginHalo.Y = pOrig.Y - 8.5;
            }
            if (_mapOriginDot != null && _txOriginDot != null)
            {
                _mapOriginDot.Fill = BrushFromHex(isOn ? "#DEDAD2" : "#B8B4AC");
                _txOriginDot.X = pOrig.X - 3.2;
                _txOriginDot.Y = pOrig.Y - 3.2;
            }

            double destFade;
            double destHaloAlpha;
            if (_mapSwitchActive)
            {
                destFade = _mapSwitchSwapped
                    ? Clamp01((_mapArcProgress - 0.50) / 0.42)
                    : Clamp01((_mapArcProgress - 0.12) / 0.55);
                destHaloAlpha = _mapSwitchSwapped
                    ? Clamp01((_mapArcProgress - 0.72) / 0.28)
                    : destFade;
            }
            else
            {
                destFade = Clamp01((z - 0.74) / 0.24);
                destHaloAlpha = isOn
                    ? Clamp01((arcU - 0.72) / 0.28)
                    : (isTrans ? Clamp01((arcU - 0.50) / 0.50) : 0.0);
            }

            if (_mapDestHalo != null && _txDestHalo != null && _scDestHalo != null)
            {
                _mapDestHalo.Fill = BrushFromHex(isOn ? "#347C9E89" : (isTrans ? "#2EC2A679" : "#00000000"));
                _mapDestHalo.Opacity = destHaloAlpha * destFade;
                double dSc = 0.72 + 0.34 * destHaloAlpha;
                _scDestHalo.ScaleX = dSc;
                _scDestHalo.ScaleY = dSc;
                _txDestHalo.X = pDest.X - 8.5;
                _txDestHalo.Y = pDest.Y - 8.5;
            }
            if (_mapDestDot != null && _txDestDot != null && _scDestDot != null)
            {
                _mapDestDot.Fill = BrushFromHex(isOn ? "#A8C4B2" : (isTrans ? "#D8C3A0" : "#6E7278"));
                _mapDestDot.Opacity = destFade;
                double dotPop = 1.0 + (_mapRippleActive && _mapRippleOnDest ? 0.22 * Math.Sin(Clamp01(_mapRippleProgress * 1.8) * Math.PI) : 0.0);
                _scDestDot.ScaleX = dotPop;
                _scDestDot.ScaleY = dotPop;
                _txDestDot.X = pDest.X - 3.6;
                _txDestDot.Y = pDest.Y - 3.6;
            }

            if (_mapDestRipple != null && _txDestRipple1 != null && _scDestRipple1 != null)
            {
                if (_mapRippleActive && _mapRippleOnDest)
                {
                    double rp1 = EaseOutQuint(_mapRippleProgress);
                    double s1 = Lerp(0.24, 1.05, rp1);
                    _scDestRipple1.ScaleX = s1;
                    _scDestRipple1.ScaleY = s1;
                    _mapDestRipple.Opacity = 0.62 * (1.0 - _mapRippleProgress) * destFade;
                    _txDestRipple1.X = pDest.X - 16.0;
                    _txDestRipple1.Y = pDest.Y - 16.0;
                }
                else
                {
                    _mapDestRipple.Opacity = 0.0;
                }
            }
            if (_mapDestRipple2 != null && _txDestRipple2 != null && _scDestRipple2 != null)
            {
                if (_mapRippleActive && _mapRippleOnDest && _mapRippleProgress > 0.18)
                {
                    double t2 = Clamp01((_mapRippleProgress - 0.18) / 0.82);
                    double rp2 = EaseOutQuint(t2);
                    double s2 = Lerp(0.24, 0.90, rp2);
                    _scDestRipple2.ScaleX = s2;
                    _scDestRipple2.ScaleY = s2;
                    _mapDestRipple2.Opacity = 0.38 * (1.0 - t2) * destFade;
                    _txDestRipple2.X = pDest.X - 16.0;
                    _txDestRipple2.Y = pDest.Y - 16.0;
                }
                else
                {
                    _mapDestRipple2.Opacity = 0.0;
                }
            }

            if (_mapOriginRipple != null && _txOriginRipple1 != null && _scOriginRipple1 != null)
            {
                if (_mapRippleActive && !_mapRippleOnDest)
                {
                    double rp1 = EaseOutQuint(_mapRippleProgress);
                    double s1 = Lerp(0.22, 0.92, rp1);
                    _scOriginRipple1.ScaleX = s1;
                    _scOriginRipple1.ScaleY = s1;
                    _mapOriginRipple.Opacity = 0.48 * (1.0 - _mapRippleProgress);
                    _txOriginRipple1.X = pOrig.X - 16.0;
                    _txOriginRipple1.Y = pOrig.Y - 16.0;
                }
                else
                {
                    _mapOriginRipple.Opacity = 0.0;
                }
            }
            if (_mapOriginRipple2 != null && _txOriginRipple2 != null && _scOriginRipple2 != null)
            {
                if (_mapRippleActive && !_mapRippleOnDest && _mapRippleProgress > 0.18)
                {
                    double t2 = Clamp01((_mapRippleProgress - 0.18) / 0.82);
                    double rp2 = EaseOutQuint(t2);
                    double s2 = Lerp(0.22, 0.76, rp2);
                    _scOriginRipple2.ScaleX = s2;
                    _scOriginRipple2.ScaleY = s2;
                    _mapOriginRipple2.Opacity = 0.30 * (1.0 - t2);
                    _txOriginRipple2.X = pOrig.X - 16.0;
                    _txOriginRipple2.Y = pOrig.Y - 16.0;
                }
                else
                {
                    _mapOriginRipple2.Opacity = 0.0;
                }
            }

            if (_mapOriginLabel != null && _txOriginLabel != null)
            {
                if (_cachedOriginLabelText != _originCity)
                {
                    _cachedOriginLabelText = _originCity;
                    _mapOriginLabel.Text = _originCity;
                    _mapOriginLabel.Measure(new System.Windows.Size(double.PositiveInfinity, double.PositiveInfinity));
                    _cachedOriginLabelW = _mapOriginLabel.DesiredSize.Width;
                }
                _mapOriginLabel.Foreground = BrushFromHex(isOn ? "#C8C4BC" : "#DEDAD2");
                double lw = _cachedOriginLabelW;
                double ox = pOrig.X + 9.0;
                if (ox + lw > w - 28.0) ox = pOrig.X - lw - 9.0;
                ox = Math.Max(14.0, Math.Min(w - lw - 20.0, ox));
                double oy = pOrig.Y - 7.0;
                if (oy > h - 38.0 && ox < (w * 0.5 + 44.0) && (ox + lw) > (w * 0.5 - 44.0))
                {
                    oy = h - 42.0;
                }
                oy = Math.Max(34.0, Math.Min(h - 20.0, oy));
                _txOriginLabel.X = ox;
                _txOriginLabel.Y = oy;
            }

            if (_mapDestLabel != null && _txDestLabel != null)
            {
                if (_cachedDestLabelText != _dispDestCity)
                {
                    _cachedDestLabelText = _dispDestCity;
                    _mapDestLabel.Text = _dispDestCity;
                    _mapDestLabel.Measure(new System.Windows.Size(double.PositiveInfinity, double.PositiveInfinity));
                    _cachedDestLabelW = _mapDestLabel.DesiredSize.Width;
                }
                _mapDestLabel.Foreground = BrushFromHex(isOn ? "#DEDAD2" : "#9AA0A8");
                _mapDestLabel.Opacity = destFade;
                double dw = _cachedDestLabelW;
                double lx = ((pDest.X + 12.0 + dw) > (w - 20.0)) ? (pDest.X - dw - 10.0) : (pDest.X + 12.0);
                lx = Math.Max(14.0, Math.Min(w - dw - 20.0, lx));
                double ly = Math.Max(28.0, Math.Min(h - 44.0, pDest.Y - 12.0));
                _txDestLabel.X = lx;
                _txDestLabel.Y = ly;
            }

            if (_mapRouteHeader != null)
            {
                bool showRouteTitle = _mapTargetShowRoute || (z > 0.45);
                _mapRouteHeader.Text = showRouteTitle ? (_originCity + " \u2192 " + _dispDestCity) : _originCity;
            }
            if (_mapOriginIpText != null)
            {
                _mapOriginIpText.Text = string.IsNullOrEmpty(_originIp)
                    ? "Прямой маршрут"
                    : ("Без VPN: " + _originIp);
                _mapOriginIpText.ToolTip = string.Format("{0} ({1:F2}, {2:F2}) \u2192 {3} ({4:F2}, {5:F2})",
                    _originCity, _originLat, _originLon, _dispDestCity, _dispDestLat, _dispDestLon);
            }
        }

        private void LoadNodeInfoFromXrayConfig()
        {
            try
            {
                string cfgPath = File.Exists(XrayConfigPath)
                    ? XrayConfigPath
                    : System.IO.Path.Combine(AppDomain.CurrentDomain.BaseDirectory, "xray.json");
                if (!File.Exists(cfgPath)) return;
                string json = File.ReadAllText(cfgPath, Encoding.UTF8);
                JavaScriptSerializer ser = new JavaScriptSerializer();
                Dictionary<string, object> root = ser.Deserialize<Dictionary<string, object>>(json);
                if (root == null) return;
                object outboundsObj;
                if (!root.TryGetValue("outbounds", out outboundsObj) || !(outboundsObj is IEnumerable)) return;
                foreach (object item in (IEnumerable)outboundsObj)
                {
                    Dictionary<string, object> ob = item as Dictionary<string, object>;
                    if (ob == null) continue;
                    if (!string.Equals(GetStr(ob, "tag"), "proxy", StringComparison.OrdinalIgnoreCase)) continue;
                    object settingsObj;
                    if (!ob.TryGetValue("settings", out settingsObj)) break;
                    Dictionary<string, object> settings = settingsObj as Dictionary<string, object>;
                    if (settings == null) break;
                    object vnextObj;
                    if (!settings.TryGetValue("vnext", out vnextObj) || !(vnextObj is IEnumerable)) break;
                    foreach (object vItem in (IEnumerable)vnextObj)
                    {
                        Dictionary<string, object> vn = vItem as Dictionary<string, object>;
                        if (vn == null) continue;
                        string addr = GetStr(vn, "address");
                        int port = GetInt(vn, "port");
                        if (!string.IsNullOrEmpty(addr)) _vpnServerHost = addr;
                        if (port > 0) _vpnServerPort = port;
                        break;
                    }
                    break;
                }
            }
            catch { }
        }

        private void LoadLocalVersion()
        {
            try
            {
                string exeDir = "";
                try
                {
                    string loc = System.Reflection.Assembly.GetExecutingAssembly().Location;
                    if (!string.IsNullOrEmpty(loc)) exeDir = System.IO.Path.GetDirectoryName(loc);
                }
                catch { }
                if (string.IsNullOrEmpty(exeDir)) exeDir = AppDomain.CurrentDomain.BaseDirectory;
                string localVerPath = System.IO.Path.Combine(exeDir, "version.txt");
                string verPath = File.Exists(localVerPath) ? localVerPath : VersionFilePath;
                if (!File.Exists(verPath)) return;
                string raw = File.ReadAllText(verPath, Encoding.UTF8).Trim().TrimStart('v', 'V');
                if (!string.IsNullOrEmpty(raw) && raw.Length <= 24)
                {
                    _appVersion = raw;
                }
            }
            catch { }
        }

        public static string DetectAppMode(string exePath)
        {
            if (string.IsNullOrEmpty(exePath)) return "proxy_env";
            string leaf = System.IO.Path.GetFileName(exePath).ToLowerInvariant();
            string low = exePath.ToLowerInvariant();
            if (leaf == "serein.exe" || leaf.Contains("serein"))
            {
                return "serein_tun";
            }
            if (leaf == "discord.exe" || leaf == "discordptb.exe" || leaf == "discordcanary.exe")
            {
                return "discord_tun";
            }
            if (leaf == "firefox.exe" || leaf == "librewolf.exe" || leaf == "waterfox.exe" || leaf == "floorp.exe" || leaf == "zen.exe")
            {
                return "gecko";
            }
            if (leaf == "msedge.exe" || leaf == "brave.exe" || leaf == "vivaldi.exe" || leaf == "chromium.exe" || leaf == "thorium.exe" ||
                (leaf == "chrome.exe" && !low.Contains("centbrowser")))
            {
                return "chromium_policy";
            }
            if (leaf == "opera.exe" || (leaf == "launcher.exe" && low.Contains("opera")) ||
                (leaf == "browser.exe" && low.Contains("yandex")) || leaf == "arc.exe")
            {
                return "chromium_lnk";
            }
            if (leaf == "chrome.exe" || leaf == "code.exe" ||
                leaf == "cursor.exe" || leaf == "obsidian.exe" || leaf == "notion.exe" || leaf == "slack.exe" ||
                leaf == "element.exe" || leaf == "chatgpt.exe")
            {
                return "chromium";
            }
            try
            {
                string dir = System.IO.Path.GetDirectoryName(exePath);
                if (!string.IsNullOrEmpty(dir) && Directory.Exists(dir))
                {
                    if (File.Exists(System.IO.Path.Combine(dir, "chrome_elf.dll")) ||
                        File.Exists(System.IO.Path.Combine(dir, "chrome_100_percent.pak")) ||
                        File.Exists(System.IO.Path.Combine(dir, "icudtl.dat")))
                    {
                        return "chromium";
                    }
                }
            }
            catch { }
            return "proxy_env";
        }

        private void BuildWindow()
        {
            ApplyMatteScrollBarStyle(this);
            this.Title = "UnityMesh VPN";
            this.Width = 396;
            double workH = SystemParameters.WorkArea.Height;
            this.Height = (workH > 120.0) ? Math.Min(636.0, workH - 24.0) : 636.0;
            this.SizeToContent = SizeToContent.Manual;
            this.ResizeMode = ResizeMode.CanMinimize;
            this.WindowStyle = WindowStyle.None;
            this.AllowsTransparency = true;
            this.Background = WpfBrushes.Transparent;
            this.WindowStartupLocation = WindowStartupLocation.CenterScreen;
            this.FontFamily = new System.Windows.Media.FontFamily("Segoe UI");

            try
            {
                if (File.Exists(AppIcoPath))
                {
                    byte[] icoBytes = File.ReadAllBytes(AppIcoPath);
                    using (MemoryStream ms = new MemoryStream(icoBytes))
                    {
                        this.Icon = System.Windows.Media.Imaging.BitmapFrame.Create(
                            ms,
                            System.Windows.Media.Imaging.BitmapCreateOptions.None,
                            System.Windows.Media.Imaging.BitmapCacheOption.OnLoad);
                    }
                }
                else
                {
                    using (System.Drawing.Icon exeIco = System.Drawing.Icon.ExtractAssociatedIcon(System.Reflection.Assembly.GetExecutingAssembly().Location))
                    {
                        if (exeIco != null)
                        {
                            this.Icon = Imaging.CreateBitmapSourceFromHIcon(
                                exeIco.Handle,
                                Int32Rect.Empty,
                                System.Windows.Media.Imaging.BitmapSizeOptions.FromEmptyOptions());
                        }
                    }
                }
            }
            catch { }

            this.Closing += MainWindow_Closing;
            this.StateChanged += MainWindow_StateChanged;
            this.IsVisibleChanged += MainWindow_IsVisibleChanged;

            string powerDiscBtnXaml =
                "<ControlTemplate xmlns=\"http://schemas.microsoft.com/winfx/2006/xaml/presentation\" xmlns:x=\"http://schemas.microsoft.com/winfx/2006/xaml\" TargetType=\"Button\">" +
                "<Border x:Name=\"bd\" Background=\"Transparent\" RenderTransformOrigin=\"0.5,0.5\" SnapsToDevicePixels=\"True\">" +
                "<Border.RenderTransform><ScaleTransform x:Name=\"bdScale\" ScaleX=\"1\" ScaleY=\"1\"/></Border.RenderTransform>" +
                "<ContentPresenter HorizontalAlignment=\"Center\" VerticalAlignment=\"Center\"/>" +
                "</Border>" +
                "<ControlTemplate.Triggers>" +
                "<Trigger Property=\"IsMouseOver\" Value=\"True\"><Setter TargetName=\"bd\" Property=\"Opacity\" Value=\"0.92\"/></Trigger>" +
                "<Trigger Property=\"IsPressed\" Value=\"True\">" +
                "<Trigger.EnterActions><BeginStoryboard><Storyboard>" +
                "<DoubleAnimation Storyboard.TargetName=\"bdScale\" Storyboard.TargetProperty=\"ScaleX\" To=\"0.94\" Duration=\"0:0:0.08\"/>" +
                "<DoubleAnimation Storyboard.TargetName=\"bdScale\" Storyboard.TargetProperty=\"ScaleY\" To=\"0.94\" Duration=\"0:0:0.08\"/>" +
                "</Storyboard></BeginStoryboard></Trigger.EnterActions>" +
                "<Trigger.ExitActions><BeginStoryboard><Storyboard>" +
                "<DoubleAnimation Storyboard.TargetName=\"bdScale\" Storyboard.TargetProperty=\"ScaleX\" To=\"1.0\" Duration=\"0:0:0.14\"/>" +
                "<DoubleAnimation Storyboard.TargetName=\"bdScale\" Storyboard.TargetProperty=\"ScaleY\" To=\"1.0\" Duration=\"0:0:0.14\"/>" +
                "</Storyboard></BeginStoryboard></Trigger.ExitActions>" +
                "</Trigger>" +
                "<Trigger Property=\"IsEnabled\" Value=\"False\"><Setter TargetName=\"bd\" Property=\"Opacity\" Value=\"0.72\"/></Trigger>" +
                "</ControlTemplate.Triggers></ControlTemplate>";
            ControlTemplate powerDiscBtnTemplate = (ControlTemplate)XamlReader.Parse(powerDiscBtnXaml);

            string flatBtnXaml =
                "<ControlTemplate xmlns=\"http://schemas.microsoft.com/winfx/2006/xaml/presentation\" xmlns:x=\"http://schemas.microsoft.com/winfx/2006/xaml\" TargetType=\"Button\">" +
                "<Border x:Name=\"bd\" CornerRadius=\"10\" Background=\"{TemplateBinding Background}\" BorderBrush=\"{TemplateBinding BorderBrush}\" BorderThickness=\"{TemplateBinding BorderThickness}\" Padding=\"{TemplateBinding Padding}\" RenderTransformOrigin=\"0.5,0.5\" SnapsToDevicePixels=\"True\" ClipToBounds=\"True\">" +
                "<Border.RenderTransform><ScaleTransform x:Name=\"bdScale\" ScaleX=\"1\" ScaleY=\"1\"/></Border.RenderTransform>" +
                "<Grid>" +
                "<Border x:Name=\"hoverMask\" Background=\"#10FFFFFF\" CornerRadius=\"9\" Opacity=\"0\" Margin=\"-8,-6\" IsHitTestVisible=\"False\"/>" +
                "<ContentPresenter HorizontalAlignment=\"Center\" VerticalAlignment=\"Center\"/>" +
                "</Grid>" +
                "</Border>" +
                "<ControlTemplate.Triggers>" +
                "<Trigger Property=\"IsMouseOver\" Value=\"True\">" +
                "<Trigger.EnterActions><BeginStoryboard><Storyboard><DoubleAnimation Storyboard.TargetName=\"hoverMask\" Storyboard.TargetProperty=\"Opacity\" To=\"1\" Duration=\"0:0:0.14\"><DoubleAnimation.EasingFunction><QuinticEase EasingMode=\"EaseOut\"/></DoubleAnimation.EasingFunction></DoubleAnimation></Storyboard></BeginStoryboard></Trigger.EnterActions>" +
                "<Trigger.ExitActions><BeginStoryboard><Storyboard><DoubleAnimation Storyboard.TargetName=\"hoverMask\" Storyboard.TargetProperty=\"Opacity\" To=\"0\" Duration=\"0:0:0.16\"><DoubleAnimation.EasingFunction><QuinticEase EasingMode=\"EaseOut\"/></DoubleAnimation.EasingFunction></DoubleAnimation></Storyboard></BeginStoryboard></Trigger.ExitActions>" +
                "</Trigger>" +
                "<Trigger Property=\"IsPressed\" Value=\"True\">" +
                "<Trigger.EnterActions><BeginStoryboard><Storyboard>" +
                "<DoubleAnimation Storyboard.TargetName=\"bdScale\" Storyboard.TargetProperty=\"ScaleX\" To=\"0.972\" Duration=\"0:0:0.09\"><DoubleAnimation.EasingFunction><QuinticEase EasingMode=\"EaseOut\"/></DoubleAnimation.EasingFunction></DoubleAnimation>" +
                "<DoubleAnimation Storyboard.TargetName=\"bdScale\" Storyboard.TargetProperty=\"ScaleY\" To=\"0.972\" Duration=\"0:0:0.09\"><DoubleAnimation.EasingFunction><QuinticEase EasingMode=\"EaseOut\"/></DoubleAnimation.EasingFunction></DoubleAnimation>" +
                "</Storyboard></BeginStoryboard></Trigger.EnterActions>" +
                "<Trigger.ExitActions><BeginStoryboard><Storyboard>" +
                "<DoubleAnimation Storyboard.TargetName=\"bdScale\" Storyboard.TargetProperty=\"ScaleX\" To=\"1.0\" Duration=\"0:0:0.18\"><DoubleAnimation.EasingFunction><QuinticEase EasingMode=\"EaseOut\"/></DoubleAnimation.EasingFunction></DoubleAnimation>" +
                "<DoubleAnimation Storyboard.TargetName=\"bdScale\" Storyboard.TargetProperty=\"ScaleY\" To=\"1.0\" Duration=\"0:0:0.18\"><DoubleAnimation.EasingFunction><QuinticEase EasingMode=\"EaseOut\"/></DoubleAnimation.EasingFunction></DoubleAnimation>" +
                "</Storyboard></BeginStoryboard></Trigger.ExitActions>" +
                "</Trigger>" +
                "<Trigger Property=\"IsEnabled\" Value=\"False\"><Setter TargetName=\"bd\" Property=\"Opacity\" Value=\"0.45\"/></Trigger>" +
                "</ControlTemplate.Triggers></ControlTemplate>";
            _flatBtnTemplate = (ControlTemplate)XamlReader.Parse(flatBtnXaml);

            string tabBtnXaml =
                "<ControlTemplate xmlns=\"http://schemas.microsoft.com/winfx/2006/xaml/presentation\" xmlns:x=\"http://schemas.microsoft.com/winfx/2006/xaml\" TargetType=\"Button\">" +
                "<Border x:Name=\"bd\" CornerRadius=\"8\" Background=\"Transparent\" Padding=\"{TemplateBinding Padding}\" RenderTransformOrigin=\"0.5,0.5\" SnapsToDevicePixels=\"True\">" +
                "<Border.RenderTransform><ScaleTransform x:Name=\"bdScale\" ScaleX=\"1\" ScaleY=\"1\"/></Border.RenderTransform>" +
                "<Grid>" +
                "<Border x:Name=\"hoverBg\" CornerRadius=\"8\" Background=\"#0DFFFFFF\" Margin=\"-4,-3\" Opacity=\"0\" IsHitTestVisible=\"False\"/>" +
                "<ContentPresenter HorizontalAlignment=\"Center\" VerticalAlignment=\"Center\"/>" +
                "</Grid>" +
                "</Border>" +
                "<ControlTemplate.Triggers>" +
                "<Trigger Property=\"IsMouseOver\" Value=\"True\">" +
                "<Trigger.EnterActions><BeginStoryboard><Storyboard><DoubleAnimation Storyboard.TargetName=\"hoverBg\" Storyboard.TargetProperty=\"Opacity\" To=\"1\" Duration=\"0:0:0.12\"/></Storyboard></BeginStoryboard></Trigger.EnterActions>" +
                "<Trigger.ExitActions><BeginStoryboard><Storyboard><DoubleAnimation Storyboard.TargetName=\"hoverBg\" Storyboard.TargetProperty=\"Opacity\" To=\"0\" Duration=\"0:0:0.15\"/></Storyboard></BeginStoryboard></Trigger.ExitActions>" +
                "</Trigger>" +
                "<Trigger Property=\"IsPressed\" Value=\"True\">" +
                "<Trigger.EnterActions><BeginStoryboard><Storyboard>" +
                "<DoubleAnimation Storyboard.TargetName=\"bdScale\" Storyboard.TargetProperty=\"ScaleX\" To=\"0.965\" Duration=\"0:0:0.07\"/>" +
                "<DoubleAnimation Storyboard.TargetName=\"bdScale\" Storyboard.TargetProperty=\"ScaleY\" To=\"0.965\" Duration=\"0:0:0.07\"/>" +
                "</Storyboard></BeginStoryboard></Trigger.EnterActions>" +
                "<Trigger.ExitActions><BeginStoryboard><Storyboard>" +
                "<DoubleAnimation Storyboard.TargetName=\"bdScale\" Storyboard.TargetProperty=\"ScaleX\" To=\"1.0\" Duration=\"0:0:0.14\"/>" +
                "<DoubleAnimation Storyboard.TargetName=\"bdScale\" Storyboard.TargetProperty=\"ScaleY\" To=\"1.0\" Duration=\"0:0:0.14\"/>" +
                "</Storyboard></BeginStoryboard></Trigger.ExitActions>" +
                "</Trigger>" +
                "</ControlTemplate.Triggers></ControlTemplate>";
            _tabBtnTemplate = (ControlTemplate)XamlReader.Parse(tabBtnXaml);

            string iconBtnXaml =
                "<ControlTemplate xmlns=\"http://schemas.microsoft.com/winfx/2006/xaml/presentation\" xmlns:x=\"http://schemas.microsoft.com/winfx/2006/xaml\" TargetType=\"Button\">" +
                "<Border x:Name=\"bd\" CornerRadius=\"8\" Background=\"Transparent\" Width=\"26\" Height=\"26\" RenderTransformOrigin=\"0.5,0.5\" SnapsToDevicePixels=\"True\">" +
                "<Border.RenderTransform><ScaleTransform x:Name=\"bdScale\" ScaleX=\"1\" ScaleY=\"1\"/></Border.RenderTransform>" +
                "<Grid>" +
                "<Border x:Name=\"hoverBg\" CornerRadius=\"8\" Background=\"#272B31\" Opacity=\"0\" IsHitTestVisible=\"False\"/>" +
                "<ContentPresenter HorizontalAlignment=\"Center\" VerticalAlignment=\"Center\"/>" +
                "</Grid>" +
                "</Border>" +
                "<ControlTemplate.Triggers>" +
                "<Trigger Property=\"IsMouseOver\" Value=\"True\">" +
                "<Trigger.EnterActions><BeginStoryboard><Storyboard><DoubleAnimation Storyboard.TargetName=\"hoverBg\" Storyboard.TargetProperty=\"Opacity\" To=\"1\" Duration=\"0:0:0.11\"/></Storyboard></BeginStoryboard></Trigger.EnterActions>" +
                "<Trigger.ExitActions><BeginStoryboard><Storyboard><DoubleAnimation Storyboard.TargetName=\"hoverBg\" Storyboard.TargetProperty=\"Opacity\" To=\"0\" Duration=\"0:0:0.14\"/></Storyboard></BeginStoryboard></Trigger.ExitActions>" +
                "</Trigger>" +
                "<Trigger Property=\"IsPressed\" Value=\"True\">" +
                "<Trigger.EnterActions><BeginStoryboard><Storyboard>" +
                "<DoubleAnimation Storyboard.TargetName=\"bdScale\" Storyboard.TargetProperty=\"ScaleX\" To=\"0.92\" Duration=\"0:0:0.07\"/>" +
                "<DoubleAnimation Storyboard.TargetName=\"bdScale\" Storyboard.TargetProperty=\"ScaleY\" To=\"0.92\" Duration=\"0:0:0.07\"/>" +
                "</Storyboard></BeginStoryboard></Trigger.EnterActions>" +
                "<Trigger.ExitActions><BeginStoryboard><Storyboard>" +
                "<DoubleAnimation Storyboard.TargetName=\"bdScale\" Storyboard.TargetProperty=\"ScaleX\" To=\"1.0\" Duration=\"0:0:0.13\"/>" +
                "<DoubleAnimation Storyboard.TargetName=\"bdScale\" Storyboard.TargetProperty=\"ScaleY\" To=\"1.0\" Duration=\"0:0:0.13\"/>" +
                "</Storyboard></BeginStoryboard></Trigger.ExitActions>" +
                "</Trigger>" +
                "<Trigger Property=\"IsEnabled\" Value=\"False\"><Setter TargetName=\"bd\" Property=\"Opacity\" Value=\"0.4\"/></Trigger>" +
                "</ControlTemplate.Triggers></ControlTemplate>";
            _iconBtnTemplate = (ControlTemplate)XamlReader.Parse(iconBtnXaml);

            string titleBtnXaml =
                "<ControlTemplate xmlns=\"http://schemas.microsoft.com/winfx/2006/xaml/presentation\" xmlns:x=\"http://schemas.microsoft.com/winfx/2006/xaml\" TargetType=\"Button\">" +
                "<Border x:Name=\"bd\" CornerRadius=\"8\" Background=\"Transparent\" Width=\"28\" Height=\"24\" RenderTransformOrigin=\"0.5,0.5\" SnapsToDevicePixels=\"True\">" +
                "<Border.RenderTransform><ScaleTransform x:Name=\"bdScale\" ScaleX=\"1\" ScaleY=\"1\"/></Border.RenderTransform>" +
                "<Grid>" +
                "<Border x:Name=\"hoverBg\" CornerRadius=\"8\" Background=\"#272B31\" Opacity=\"0\" IsHitTestVisible=\"False\"/>" +
                "<ContentPresenter HorizontalAlignment=\"Center\" VerticalAlignment=\"Center\"/>" +
                "</Grid>" +
                "</Border>" +
                "<ControlTemplate.Triggers>" +
                "<Trigger Property=\"IsMouseOver\" Value=\"True\">" +
                "<Trigger.EnterActions><BeginStoryboard><Storyboard><DoubleAnimation Storyboard.TargetName=\"hoverBg\" Storyboard.TargetProperty=\"Opacity\" To=\"1\" Duration=\"0:0:0.11\"/></Storyboard></BeginStoryboard></Trigger.EnterActions>" +
                "<Trigger.ExitActions><BeginStoryboard><Storyboard><DoubleAnimation Storyboard.TargetName=\"hoverBg\" Storyboard.TargetProperty=\"Opacity\" To=\"0\" Duration=\"0:0:0.14\"/></Storyboard></BeginStoryboard></Trigger.ExitActions>" +
                "</Trigger>" +
                "<Trigger Property=\"IsPressed\" Value=\"True\">" +
                "<Trigger.EnterActions><BeginStoryboard><Storyboard>" +
                "<DoubleAnimation Storyboard.TargetName=\"bdScale\" Storyboard.TargetProperty=\"ScaleX\" To=\"0.92\" Duration=\"0:0:0.07\"/>" +
                "<DoubleAnimation Storyboard.TargetName=\"bdScale\" Storyboard.TargetProperty=\"ScaleY\" To=\"0.92\" Duration=\"0:0:0.07\"/>" +
                "</Storyboard></BeginStoryboard></Trigger.EnterActions>" +
                "<Trigger.ExitActions><BeginStoryboard><Storyboard>" +
                "<DoubleAnimation Storyboard.TargetName=\"bdScale\" Storyboard.TargetProperty=\"ScaleX\" To=\"1.0\" Duration=\"0:0:0.13\"/>" +
                "<DoubleAnimation Storyboard.TargetName=\"bdScale\" Storyboard.TargetProperty=\"ScaleY\" To=\"1.0\" Duration=\"0:0:0.13\"/>" +
                "</Storyboard></BeginStoryboard></Trigger.ExitActions>" +
                "</Trigger>" +
                "</ControlTemplate.Triggers></ControlTemplate>";
            ControlTemplate titleBtnTemplate = (ControlTemplate)XamlReader.Parse(titleBtnXaml);

            string switchXaml =
                "<ControlTemplate xmlns=\"http://schemas.microsoft.com/winfx/2006/xaml/presentation\" xmlns:x=\"http://schemas.microsoft.com/winfx/2006/xaml\" TargetType=\"CheckBox\">" +
                "<Border x:Name=\"track\" Width=\"40\" Height=\"22\" CornerRadius=\"11\" BorderThickness=\"1\" Background=\"#262A30\" BorderBrush=\"#383D45\" Cursor=\"Hand\" SnapsToDevicePixels=\"True\" ClipToBounds=\"True\">" +
                "<Grid>" +
                "<Border x:Name=\"activeFill\" CornerRadius=\"10\" Background=\"#7C9E89\" BorderBrush=\"#8DAE99\" BorderThickness=\"1\" Margin=\"-1\" Opacity=\"0\" IsHitTestVisible=\"False\"/>" +
                "<Border x:Name=\"thumb\" Width=\"16\" Height=\"16\" CornerRadius=\"8\" Background=\"#DEDAD2\" HorizontalAlignment=\"Left\" VerticalAlignment=\"Center\" Margin=\"2,0,0,0\" RenderTransformOrigin=\"0.5,0.5\">" +
                "<Border.RenderTransform><TransformGroup><ScaleTransform x:Name=\"thumbSc\" ScaleX=\"1\" ScaleY=\"1\"/><TranslateTransform x:Name=\"thumbTx\" X=\"0\"/></TransformGroup></Border.RenderTransform>" +
                "</Border>" +
                "</Grid>" +
                "</Border>" +
                "<ControlTemplate.Triggers>" +
                "<Trigger Property=\"IsChecked\" Value=\"True\">" +
                "<Trigger.EnterActions><BeginStoryboard><Storyboard>" +
                "<DoubleAnimation Storyboard.TargetName=\"activeFill\" Storyboard.TargetProperty=\"Opacity\" To=\"1\" Duration=\"0:0:0.20\"><DoubleAnimation.EasingFunction><QuinticEase EasingMode=\"EaseOut\"/></DoubleAnimation.EasingFunction></DoubleAnimation>" +
                "<DoubleAnimation Storyboard.TargetName=\"thumbTx\" Storyboard.TargetProperty=\"X\" To=\"18\" Duration=\"0:0:0.25\"><DoubleAnimation.EasingFunction><QuinticEase EasingMode=\"EaseOut\"/></DoubleAnimation.EasingFunction></DoubleAnimation>" +
                "</Storyboard></BeginStoryboard></Trigger.EnterActions>" +
                "<Trigger.ExitActions><BeginStoryboard><Storyboard>" +
                "<DoubleAnimation Storyboard.TargetName=\"activeFill\" Storyboard.TargetProperty=\"Opacity\" To=\"0\" Duration=\"0:0:0.18\"><DoubleAnimation.EasingFunction><QuinticEase EasingMode=\"EaseOut\"/></DoubleAnimation.EasingFunction></DoubleAnimation>" +
                "<DoubleAnimation Storyboard.TargetName=\"thumbTx\" Storyboard.TargetProperty=\"X\" To=\"0\" Duration=\"0:0:0.25\"><DoubleAnimation.EasingFunction><QuinticEase EasingMode=\"EaseOut\"/></DoubleAnimation.EasingFunction></DoubleAnimation>" +
                "</Storyboard></BeginStoryboard></Trigger.ExitActions>" +
                "</Trigger>" +
                "<Trigger Property=\"IsPressed\" Value=\"True\">" +
                "<Trigger.EnterActions><BeginStoryboard><Storyboard>" +
                "<DoubleAnimation Storyboard.TargetName=\"thumbSc\" Storyboard.TargetProperty=\"ScaleX\" To=\"1.16\" Duration=\"0:0:0.09\"><DoubleAnimation.EasingFunction><QuinticEase EasingMode=\"EaseOut\"/></DoubleAnimation.EasingFunction></DoubleAnimation>" +
                "</Storyboard></BeginStoryboard></Trigger.EnterActions>" +
                "<Trigger.ExitActions><BeginStoryboard><Storyboard>" +
                "<DoubleAnimation Storyboard.TargetName=\"thumbSc\" Storyboard.TargetProperty=\"ScaleX\" To=\"1.0\" Duration=\"0:0:0.18\"><DoubleAnimation.EasingFunction><QuinticEase EasingMode=\"EaseOut\"/></DoubleAnimation.EasingFunction></DoubleAnimation>" +
                "</Storyboard></BeginStoryboard></Trigger.ExitActions>" +
                "</Trigger>" +
                "<Trigger Property=\"IsMouseOver\" Value=\"True\"><Setter TargetName=\"track\" Property=\"BorderBrush\" Value=\"#4B5360\"/></Trigger>" +
                "<Trigger Property=\"IsEnabled\" Value=\"False\"><Setter TargetName=\"track\" Property=\"Opacity\" Value=\"0.45\"/></Trigger>" +
                "</ControlTemplate.Triggers></ControlTemplate>";
            _switchTemplate = (ControlTemplate)XamlReader.Parse(switchXaml);

            Border outerMargin = new Border();
            outerMargin.Padding = new Thickness(4);
            outerMargin.Background = WpfBrushes.Transparent;

            _rootScale = new ScaleTransform(1.0, 1.0);
            _rootTranslate = new TranslateTransform(0, 0);
            TransformGroup rootTxGroup = new TransformGroup();
            rootTxGroup.Children.Add(_rootScale);
            rootTxGroup.Children.Add(_rootTranslate);
            _rootCard = new Border();
            _rootCard.Background = BrushFromHex("#181A1D");
            _rootCard.BorderBrush = BrushFromHex("#282B30");
            _rootCard.BorderThickness = new Thickness(1);
            _rootCard.CornerRadius = new CornerRadius(18);
            _rootCard.ClipToBounds = true;
            _rootCard.SnapsToDevicePixels = true;
            _rootCard.RenderTransformOrigin = new System.Windows.Point(0.5, 0.48);
            _rootCard.RenderTransform = rootTxGroup;

            Grid rootGrid = new Grid();
            _rootGrid = rootGrid;
            rootGrid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto }); // 0: Title bar
            rootGrid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto }); // 1: Top banners
            rootGrid.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) }); // 2: Tab content
            rootGrid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto }); // 3: Footer status
            rootGrid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto }); // 4: Bottom navigation

            // 1. Minimal Matte Title Bar
            Grid titleBar = new Grid();
            titleBar.Margin = new Thickness(16, 10, 12, 8);
            titleBar.Background = WpfBrushes.Transparent;
            titleBar.MouseLeftButtonDown += delegate(object sender, MouseButtonEventArgs e)
            {
                if (e.ChangedButton == MouseButton.Left) this.DragMove();
            };
            titleBar.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            titleBar.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

            StackPanel titleLeft = new StackPanel();
            titleLeft.Orientation = WpfOrientation.Horizontal;
            titleLeft.VerticalAlignment = VerticalAlignment.Center;

            Viewbox titleMark = new Viewbox();
            titleMark.Width = 16;
            titleMark.Height = 16;
            titleMark.Stretch = Stretch.Uniform;
            titleMark.VerticalAlignment = VerticalAlignment.Center;
            titleMark.Margin = new Thickness(0, 0, 7, 0);

            Canvas titleMeshCanvas = new Canvas();
            titleMeshCanvas.Width = 80;
            titleMeshCanvas.Height = 80;

            WpfBrush meshFrameBrush = BrushFromHex("#8E9299");
            WpfBrush meshNodeBrush = BrushFromHex("#DEDAD2");
            WpfBrush meshInitActiveBrush = BrushFromHex("#5E626A");

            Polygon titleHex = new Polygon();
            titleHex.Points = new PointCollection(new System.Windows.Point[]
            {
                new System.Windows.Point(40, 12),
                new System.Windows.Point(64, 26),
                new System.Windows.Point(64, 54),
                new System.Windows.Point(40, 68),
                new System.Windows.Point(16, 54),
                new System.Windows.Point(16, 26)
            });
            titleHex.Stroke = meshFrameBrush;
            titleHex.StrokeThickness = 5.4;
            titleHex.StrokeLineJoin = PenLineJoin.Round;
            titleHex.Fill = WpfBrushes.Transparent;
            titleMeshCanvas.Children.Add(titleHex);

            System.Windows.Shapes.Line spokeLeft = new System.Windows.Shapes.Line();
            spokeLeft.X1 = 16; spokeLeft.Y1 = 26; spokeLeft.X2 = 40; spokeLeft.Y2 = 40;
            spokeLeft.Stroke = meshFrameBrush; spokeLeft.StrokeThickness = 5.2;
            spokeLeft.StrokeStartLineCap = PenLineCap.Round; spokeLeft.StrokeEndLineCap = PenLineCap.Round;
            titleMeshCanvas.Children.Add(spokeLeft);

            System.Windows.Shapes.Line spokeBottom = new System.Windows.Shapes.Line();
            spokeBottom.X1 = 40; spokeBottom.Y1 = 68; spokeBottom.X2 = 40; spokeBottom.Y2 = 40;
            spokeBottom.Stroke = meshFrameBrush; spokeBottom.StrokeThickness = 5.2;
            spokeBottom.StrokeStartLineCap = PenLineCap.Round; spokeBottom.StrokeEndLineCap = PenLineCap.Round;
            titleMeshCanvas.Children.Add(spokeBottom);

            double[][] outerPts = new double[][]
            {
                new double[] { 40, 12 },
                new double[] { 16, 26 },
                new double[] { 16, 54 },
                new double[] { 40, 68 },
                new double[] { 64, 54 }
            };
            foreach (double[] pt in outerPts)
            {
                Ellipse node = new Ellipse();
                node.Width = 9;
                node.Height = 9;
                node.Fill = meshNodeBrush;
                Canvas.SetLeft(node, pt[0] - 4.5);
                Canvas.SetTop(node, pt[1] - 4.5);
                titleMeshCanvas.Children.Add(node);
            }

            _titleMeshActiveSpoke = new System.Windows.Shapes.Line();
            _titleMeshActiveSpoke.X1 = 40; _titleMeshActiveSpoke.Y1 = 40;
            _titleMeshActiveSpoke.X2 = 64; _titleMeshActiveSpoke.Y2 = 26;
            _titleMeshActiveSpoke.Stroke = meshInitActiveBrush;
            _titleMeshActiveSpoke.StrokeThickness = 6.8;
            _titleMeshActiveSpoke.StrokeStartLineCap = PenLineCap.Round;
            _titleMeshActiveSpoke.StrokeEndLineCap = PenLineCap.Round;
            titleMeshCanvas.Children.Add(_titleMeshActiveSpoke);

            _titleMeshCenterNode = new Ellipse();
            _titleMeshCenterNode.Width = 13;
            _titleMeshCenterNode.Height = 13;
            _titleMeshCenterNode.Fill = meshInitActiveBrush;
            Canvas.SetLeft(_titleMeshCenterNode, 40 - 6.5);
            Canvas.SetTop(_titleMeshCenterNode, 40 - 6.5);
            titleMeshCanvas.Children.Add(_titleMeshCenterNode);

            _titleMeshTopNode = new Ellipse();
            _titleMeshTopNode.Width = 15;
            _titleMeshTopNode.Height = 15;
            _titleMeshTopNode.Fill = meshInitActiveBrush;
            Canvas.SetLeft(_titleMeshTopNode, 64 - 7.5);
            Canvas.SetTop(_titleMeshTopNode, 26 - 7.5);
            titleMeshCanvas.Children.Add(_titleMeshTopNode);

            titleMark.Child = titleMeshCanvas;

            TextBlock titleText = new TextBlock();
            titleText.Text = "UnityMesh";
            titleText.Foreground = BrushFromHex("#DEDAD2");
            titleText.FontSize = 13.8;
            titleText.FontWeight = FontWeights.SemiBold;
            titleText.VerticalAlignment = VerticalAlignment.Center;

            titleLeft.Children.Add(titleMark);
            titleLeft.Children.Add(titleText);

            _verBadge = new Border();
            _verBadge.Background = BrushFromHex("#202327");
            _verBadge.BorderBrush = BrushFromHex("#2C3036");
            _verBadge.BorderThickness = new Thickness(1);
            _verBadge.CornerRadius = new CornerRadius(8);
            _verBadge.Padding = new Thickness(6.5, 1.5, 6.5, 1.5);
            _verBadge.Margin = new Thickness(7, 0, 0, 0);
            _verBadge.VerticalAlignment = VerticalAlignment.Center;
            _verBadge.Visibility = string.IsNullOrEmpty(_appVersion) ? Visibility.Collapsed : Visibility.Visible;
            _verBadge.MouseLeftButtonDown += delegate(object sender, MouseButtonEventArgs e)
            {
                if (!string.IsNullOrEmpty(_availableUpdateVer))
                {
                    e.Handled = true;
                    LaunchUpdater();
                }
            };

            _verBadgeText = new TextBlock();
            _verBadgeText.Text = string.IsNullOrEmpty(_appVersion) ? "" : ("v" + _appVersion);
            _verBadgeText.Foreground = BrushFromHex("#8E9299");
            _verBadgeText.FontSize = 9.8;
            _verBadgeText.FontWeight = FontWeights.Medium;
            _verBadge.Child = _verBadgeText;
            titleLeft.Children.Add(_verBadge);

            Grid.SetColumn(titleLeft, 0);

            StackPanel winBtns = new StackPanel();
            winBtns.Orientation = WpfOrientation.Horizontal;

            WpfButton minBtn = new WpfButton();
            minBtn.Template = titleBtnTemplate;
            minBtn.Content = new TextBlock { Text = "\u2014", Foreground = BrushFromHex("#8E9299"), FontSize = 11.2 };
            minBtn.ToolTip = "Свернуть";
            minBtn.Cursor = System.Windows.Input.Cursors.Hand;
            minBtn.Click += delegate { this.WindowState = WindowState.Minimized; };

            WpfButton closeBtn = new WpfButton();
            closeBtn.Template = titleBtnTemplate;
            closeBtn.Content = new TextBlock { Text = "\u2715", Foreground = BrushFromHex("#8E9299"), FontSize = 11.2 };
            closeBtn.ToolTip = "Закрыть";
            closeBtn.Cursor = System.Windows.Input.Cursors.Hand;
            closeBtn.Margin = new Thickness(2, 0, 0, 0);
            closeBtn.Click += delegate { this.Close(); };

            winBtns.Children.Add(minBtn);
            winBtns.Children.Add(closeBtn);
            Grid.SetColumn(winBtns, 1);

            titleBar.Children.Add(titleLeft);
            titleBar.Children.Add(winBtns);
            Grid.SetRow(titleBar, 0);
            rootGrid.Children.Add(titleBar);

            // 2. Daemon Offline & Silent Update Banners
            _daemonBanner = new Border();
            _daemonBanner.Background = BrushFromHex("#262018");
            _daemonBanner.BorderBrush = BrushFromHex("#544632");
            _daemonBanner.BorderThickness = new Thickness(1);
            _daemonBanner.CornerRadius = new CornerRadius(10);
            _daemonBanner.Padding = new Thickness(10, 6, 10, 6);
            _daemonBanner.Margin = new Thickness(0, 0, 0, 7);
            _daemonBanner.Visibility = Visibility.Collapsed;

            Grid bannerGrid = new Grid();
            bannerGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            bannerGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

            TextBlock bannerMsg = new TextBlock();
            bannerMsg.Text = "Служба не запущена";
            bannerMsg.Foreground = BrushFromHex("#D8C3A0");
            bannerMsg.FontSize = 11.4;
            bannerMsg.VerticalAlignment = VerticalAlignment.Center;
            Grid.SetColumn(bannerMsg, 0);

            _startSvcBtn = new WpfButton();
            _startSvcBtn.Template = _flatBtnTemplate;
            _startSvcBtn.Content = new TextBlock { Text = "Запустить (UAC)", Foreground = BrushFromHex("#D8C3A0"), FontSize = 10.8, FontWeight = FontWeights.SemiBold };
            _startSvcBtn.Background = BrushFromHex("#332A1E");
            _startSvcBtn.BorderBrush = BrushFromHex("#6B573D");
            _startSvcBtn.BorderThickness = new Thickness(1);
            _startSvcBtn.Padding = new Thickness(9, 4, 9, 4);
            _startSvcBtn.Cursor = System.Windows.Input.Cursors.Hand;
            _startSvcBtn.Click += StartServiceBtn_Click;
            Grid.SetColumn(_startSvcBtn, 1);

            bannerGrid.Children.Add(bannerMsg);
            bannerGrid.Children.Add(_startSvcBtn);
            _daemonBanner.Child = bannerGrid;

            _updateCardTranslate = new TranslateTransform(0.0, 0.0);
            _updateProgressCard = new Border();
            _updateProgressCard.Background = BrushFromHex("#202327");
            _updateProgressCard.BorderBrush = BrushFromHex("#383D45");
            _updateProgressCard.BorderThickness = new Thickness(1);
            _updateProgressCard.CornerRadius = new CornerRadius(10);
            _updateProgressCard.Padding = new Thickness(10, 7, 10, 7);
            _updateProgressCard.Margin = new Thickness(0, 0, 0, 7);
            _updateProgressCard.RenderTransform = _updateCardTranslate;
            _updateProgressCard.Visibility = Visibility.Collapsed;

            StackPanel updProgStack = new StackPanel();
            Grid updHeaderRow = new Grid();
            updHeaderRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            updHeaderRow.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

            _updateProgressText = new TextBlock();
            _updateProgressText.Text = "Обновление...";
            _updateProgressText.Foreground = BrushFromHex("#DEDAD2");
            _updateProgressText.FontSize = 11;
            _updateProgressText.FontWeight = FontWeights.Medium;
            _updateProgressText.TextTrimming = TextTrimming.CharacterEllipsis;
            Grid.SetColumn(_updateProgressText, 0);

            _updateProgressPctText = new TextBlock();
            _updateProgressPctText.Text = "0%";
            _updateProgressPctText.Foreground = BrushFromHex("#A8C4B2");
            _updateProgressPctText.FontSize = 10.6;
            _updateProgressPctText.FontWeight = FontWeights.SemiBold;
            _updateProgressPctText.Margin = new Thickness(8, 0, 0, 0);
            Grid.SetColumn(_updateProgressPctText, 1);

            updHeaderRow.Children.Add(_updateProgressText);
            updHeaderRow.Children.Add(_updateProgressPctText);
            updProgStack.Children.Add(updHeaderRow);

            Border progTrack = new Border();
            progTrack.Height = 4.5;
            progTrack.CornerRadius = new CornerRadius(2.25);
            progTrack.Background = BrushFromHex("#282C32");
            progTrack.Margin = new Thickness(0, 6, 0, 0);
            progTrack.ClipToBounds = true;

            _updateProgFillScale = new ScaleTransform(0.0, 1.0);
            _updateProgFill = new Border();
            _updateProgFill.Height = 4.5;
            _updateProgFill.CornerRadius = new CornerRadius(2.25);
            _updateProgFill.Background = BrushFromHex("#7C9E89");
            _updateProgFill.HorizontalAlignment = WpfHorizontalAlignment.Stretch;
            _updateProgFill.RenderTransformOrigin = new System.Windows.Point(0.0, 0.5);
            _updateProgFill.RenderTransform = _updateProgFillScale;
            progTrack.Child = _updateProgFill;

            updProgStack.Children.Add(progTrack);
            _updateProgressCard.Child = updProgStack;

            StackPanel topBanners = new StackPanel();
            topBanners.Margin = new Thickness(16, 0, 16, 0);
            topBanners.Children.Add(_daemonBanner);
            topBanners.Children.Add(_updateProgressCard);
            Grid.SetRow(topBanners, 1);
            rootGrid.Children.Add(topBanners);

            // 3. Tab Host
            Grid tabHost = new Grid();
            tabHost.ClipToBounds = true;
            Grid.SetRow(tabHost, 2);

            // --- TAB 0: TUNNEL / CARTOGRAPHIC HOME ---
            _tabHomeScale = new ScaleTransform(1.0, 1.0);
            _tabHomeTranslate = new TranslateTransform(0, 0);
            TransformGroup homeTxGroup = new TransformGroup();
            homeTxGroup.Children.Add(_tabHomeScale);
            homeTxGroup.Children.Add(_tabHomeTranslate);
            Grid homeGrid = new Grid();
            homeGrid.RenderTransformOrigin = new System.Windows.Point(0.5, 0.45);
            homeGrid.RenderTransform = homeTxGroup;
            homeGrid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto }); // Cartographic Hero Map + Power Button
            homeGrid.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) }); // Flat Architectural Telemetry & Controls

            homeGrid.ClipToBounds = false;
            Grid mapHeroWrap = new Grid();
            mapHeroWrap.Height = 198;
            mapHeroWrap.VerticalAlignment = VerticalAlignment.Top;
            mapHeroWrap.ClipToBounds = false;
            Panel.SetZIndex(mapHeroWrap, 2);

            Border mapBg = new Border();
            mapBg.Height = 170;
            mapBg.VerticalAlignment = VerticalAlignment.Top;
            mapBg.Background = BrushFromHex("#141619");
            mapBg.BorderBrush = BrushFromHex("#23262B");
            mapBg.BorderThickness = new Thickness(0, 1, 0, 1);
            mapBg.ClipToBounds = true;

            Grid mapSurface = new Grid();

            _mapCanvas = new Canvas();
            _mapCanvas.HorizontalAlignment = WpfHorizontalAlignment.Stretch;
            _mapCanvas.VerticalAlignment = VerticalAlignment.Stretch;
            _mapCanvas.ClipToBounds = true;
            _mapCanvas.SizeChanged += delegate
            {
                if (!_mapAnimActive && !_mapSwitchActive && _mapCanvas.ActualWidth > 60.0 && _mapCanvas.ActualHeight > 60.0)
                {
                    ComputeRouteCameraTarget(_originLat, _originLon, _dispDestLat, _dispDestLon, _mapCanvas.ActualWidth, _mapCanvas.ActualHeight, !_mapTargetShowRoute, out _camCx, out _camCy, out _camLogScale);
                    _camInitialized = true;
                }
                RenderRouteMap();
            };

            _mapWorldScale = new ScaleTransform(1.0, 1.0);
            _mapWorldTranslate = new TranslateTransform(0.0, 0.0);
            TransformGroup worldTxGroup = new TransformGroup();
            worldTxGroup.Children.Add(_mapWorldScale);
            worldTxGroup.Children.Add(_mapWorldTranslate);

            _mapWorldLayer = new Canvas();
            _mapWorldLayer.IsHitTestVisible = false;
            _mapWorldLayer.RenderTransform = worldTxGroup;
            BitmapCache worldCache = new BitmapCache();
            worldCache.RenderAtScale = 2.5;
            worldCache.SnapsToDevicePixels = false;
            _mapWorldLayer.CacheMode = worldCache;

            _mapGridPath = new WpfPath();
            _mapGridPath.Stroke = BrushFromHex("#1A1D22");
            _mapGridPath.StrokeThickness = 0.48;
            _mapGridPath.IsHitTestVisible = false;

            _mapLandPath = new WpfPath();
            _mapLandPath.Fill = BrushFromHex("#1F2329");
            _mapLandPath.Stroke = BrushFromHex("#2D323B");
            _mapLandPath.StrokeThickness = 0.72;
            _mapLandPath.StrokeLineJoin = PenLineJoin.Round;
            _mapLandPath.IsHitTestVisible = false;

            _mapSeaCutoutPath = new WpfPath();
            _mapSeaCutoutPath.Fill = BrushFromHex("#141619");
            _mapSeaCutoutPath.Stroke = BrushFromHex("#2D323B");
            _mapSeaCutoutPath.StrokeThickness = 0.72;
            _mapSeaCutoutPath.StrokeLineJoin = PenLineJoin.Round;
            _mapSeaCutoutPath.IsHitTestVisible = false;

            _mapWorldLayer.Children.Add(_mapGridPath);
            _mapWorldLayer.Children.Add(_mapLandPath);
            _mapWorldLayer.Children.Add(_mapSeaCutoutPath);

            _mapArcGlowBrush = new SolidColorBrush(ColorFromHex("#2A78808A"));
            _mapArcBrush = new SolidColorBrush(ColorFromHex("#78808A"));
            _mapArcHeadBrush = new SolidColorBrush(ColorFromHex("#C2C6CE"));
            _mapArcTipCoreBrush = new SolidColorBrush(ColorFromHex("#DEDAD2"));

            _mapTipGlowSage = CreateSoftGlowBrush("#A8C4B2");
            _mapTipGlowSand = CreateSoftGlowBrush("#D8C3A0");
            _mapTipGlowAsh = CreateSoftGlowBrush("#B8BCC4");

            _mapArcGlowPath = new WpfPath();
            _mapArcGlowPath.Stroke = _mapArcGlowBrush;
            _mapArcGlowPath.StrokeThickness = 5.4;
            _mapArcGlowPath.StrokeStartLineCap = PenLineCap.Round;
            _mapArcGlowPath.StrokeEndLineCap = PenLineCap.Round;
            _mapArcGlowPath.Visibility = Visibility.Collapsed;
            _mapArcGlowPath.IsHitTestVisible = false;

            _mapArcPath = new WpfPath();
            _mapArcPath.Stroke = _mapArcBrush;
            _mapArcPath.StrokeThickness = 1.65;
            _mapArcPath.StrokeStartLineCap = PenLineCap.Round;
            _mapArcPath.StrokeEndLineCap = PenLineCap.Round;
            _mapArcPath.IsHitTestVisible = false;

            _mapArcHeadPath = new WpfPath();
            _mapArcHeadPath.Stroke = _mapArcHeadBrush;
            _mapArcHeadPath.StrokeThickness = 2.4;
            _mapArcHeadPath.StrokeStartLineCap = PenLineCap.Round;
            _mapArcHeadPath.StrokeEndLineCap = PenLineCap.Round;
            _mapArcHeadPath.Visibility = Visibility.Collapsed;
            _mapArcHeadPath.IsHitTestVisible = false;

            _mapArcTipHalo = new Ellipse();
            _mapArcTipHalo.Width = 22;
            _mapArcTipHalo.Height = 22;
            _mapArcTipHalo.Opacity = 0.0;
            _mapArcTipHalo.IsHitTestVisible = false;
            _mapArcTipHalo.RenderTransformOrigin = new System.Windows.Point(0.5, 0.5);
            _scArcTipHalo = new ScaleTransform(1.0, 1.0);
            _txArcTipHalo = new TranslateTransform(0.0, 0.0);
            TransformGroup tgTipHalo = new TransformGroup();
            tgTipHalo.Children.Add(_scArcTipHalo);
            tgTipHalo.Children.Add(_txArcTipHalo);
            _mapArcTipHalo.RenderTransform = tgTipHalo;

            _mapArcTipDot = new Ellipse();
            _mapArcTipDot.Width = 5.2;
            _mapArcTipDot.Height = 5.2;
            _mapArcTipDot.Fill = _mapArcTipCoreBrush;
            _mapArcTipDot.Opacity = 0.0;
            _mapArcTipDot.IsHitTestVisible = false;
            _mapArcTipDot.RenderTransformOrigin = new System.Windows.Point(0.5, 0.5);
            _scArcTipDot = new ScaleTransform(1.0, 1.0);
            _txArcTipDot = new TranslateTransform(0.0, 0.0);
            TransformGroup tgTipDot = new TransformGroup();
            tgTipDot.Children.Add(_scArcTipDot);
            tgTipDot.Children.Add(_txArcTipDot);
            _mapArcTipDot.RenderTransform = tgTipDot;

            _mapOriginRipple = new Ellipse();
            _mapOriginRipple.Width = 32;
            _mapOriginRipple.Height = 32;
            _mapOriginRipple.Stroke = BrushFromHex("#DEDAD2");
            _mapOriginRipple.StrokeThickness = 1.25;
            _mapOriginRipple.Opacity = 0.0;
            _mapOriginRipple.IsHitTestVisible = false;
            _mapOriginRipple.RenderTransformOrigin = new System.Windows.Point(0.5, 0.5);
            _scOriginRipple1 = new ScaleTransform(1.0, 1.0);
            _txOriginRipple1 = new TranslateTransform(0.0, 0.0);
            TransformGroup tgOr1 = new TransformGroup();
            tgOr1.Children.Add(_scOriginRipple1);
            tgOr1.Children.Add(_txOriginRipple1);
            _mapOriginRipple.RenderTransform = tgOr1;

            _mapOriginRipple2 = new Ellipse();
            _mapOriginRipple2.Width = 32;
            _mapOriginRipple2.Height = 32;
            _mapOriginRipple2.Stroke = BrushFromHex("#B8B4AC");
            _mapOriginRipple2.StrokeThickness = 1.0;
            _mapOriginRipple2.Opacity = 0.0;
            _mapOriginRipple2.IsHitTestVisible = false;
            _mapOriginRipple2.RenderTransformOrigin = new System.Windows.Point(0.5, 0.5);
            _scOriginRipple2 = new ScaleTransform(1.0, 1.0);
            _txOriginRipple2 = new TranslateTransform(0.0, 0.0);
            TransformGroup tgOr2 = new TransformGroup();
            tgOr2.Children.Add(_scOriginRipple2);
            tgOr2.Children.Add(_txOriginRipple2);
            _mapOriginRipple2.RenderTransform = tgOr2;

            _mapDestRipple = new Ellipse();
            _mapDestRipple.Width = 32;
            _mapDestRipple.Height = 32;
            _mapDestRipple.Stroke = BrushFromHex("#7C9E89");
            _mapDestRipple.StrokeThickness = 1.35;
            _mapDestRipple.Opacity = 0.0;
            _mapDestRipple.IsHitTestVisible = false;
            _mapDestRipple.RenderTransformOrigin = new System.Windows.Point(0.5, 0.5);
            _scDestRipple1 = new ScaleTransform(1.0, 1.0);
            _txDestRipple1 = new TranslateTransform(0.0, 0.0);
            TransformGroup tgDr1 = new TransformGroup();
            tgDr1.Children.Add(_scDestRipple1);
            tgDr1.Children.Add(_txDestRipple1);
            _mapDestRipple.RenderTransform = tgDr1;

            _mapDestRipple2 = new Ellipse();
            _mapDestRipple2.Width = 32;
            _mapDestRipple2.Height = 32;
            _mapDestRipple2.Stroke = BrushFromHex("#A8C4B2");
            _mapDestRipple2.StrokeThickness = 1.05;
            _mapDestRipple2.Opacity = 0.0;
            _mapDestRipple2.IsHitTestVisible = false;
            _mapDestRipple2.RenderTransformOrigin = new System.Windows.Point(0.5, 0.5);
            _scDestRipple2 = new ScaleTransform(1.0, 1.0);
            _txDestRipple2 = new TranslateTransform(0.0, 0.0);
            TransformGroup tgDr2 = new TransformGroup();
            tgDr2.Children.Add(_scDestRipple2);
            tgDr2.Children.Add(_txDestRipple2);
            _mapDestRipple2.RenderTransform = tgDr2;

            _mapDestHalo = new Ellipse();
            _mapDestHalo.Width = 17;
            _mapDestHalo.Height = 17;
            _mapDestHalo.Fill = BrushFromHex("#00000000");
            _mapDestHalo.IsHitTestVisible = false;
            _mapDestHalo.RenderTransformOrigin = new System.Windows.Point(0.5, 0.5);
            _scDestHalo = new ScaleTransform(1.0, 1.0);
            _txDestHalo = new TranslateTransform(0.0, 0.0);
            TransformGroup tgDh = new TransformGroup();
            tgDh.Children.Add(_scDestHalo);
            tgDh.Children.Add(_txDestHalo);
            _mapDestHalo.RenderTransform = tgDh;

            _mapOriginHalo = new Ellipse();
            _mapOriginHalo.Width = 17;
            _mapOriginHalo.Height = 17;
            _mapOriginHalo.Fill = BrushFromHex("#24DEDAD2");
            _mapOriginHalo.IsHitTestVisible = false;
            _mapOriginHalo.RenderTransformOrigin = new System.Windows.Point(0.5, 0.5);
            _scOriginHalo = new ScaleTransform(1.0, 1.0);
            _txOriginHalo = new TranslateTransform(0.0, 0.0);
            TransformGroup tgOh = new TransformGroup();
            tgOh.Children.Add(_scOriginHalo);
            tgOh.Children.Add(_txOriginHalo);
            _mapOriginHalo.RenderTransform = tgOh;

            _mapOriginDot = new Ellipse();
            _mapOriginDot.Width = 6.4;
            _mapOriginDot.Height = 6.4;
            _mapOriginDot.Fill = BrushFromHex("#8E9299");
            _mapOriginDot.IsHitTestVisible = false;
            _txOriginDot = new TranslateTransform(0.0, 0.0);
            _mapOriginDot.RenderTransform = _txOriginDot;

            _mapDestDot = new Ellipse();
            _mapDestDot.Width = 7.2;
            _mapDestDot.Height = 7.2;
            _mapDestDot.Fill = BrushFromHex("#6E7278");
            _mapDestDot.IsHitTestVisible = false;
            _mapDestDot.RenderTransformOrigin = new System.Windows.Point(0.5, 0.5);
            _scDestDot = new ScaleTransform(1.0, 1.0);
            _txDestDot = new TranslateTransform(0.0, 0.0);
            TransformGroup tgDd = new TransformGroup();
            tgDd.Children.Add(_scDestDot);
            tgDd.Children.Add(_txDestDot);
            _mapDestDot.RenderTransform = tgDd;

            _mapOriginLabel = new TextBlock();
            _mapOriginLabel.Text = "Определяем...";
            _mapOriginLabel.Foreground = BrushFromHex("#8E9299");
            _mapOriginLabel.FontSize = 9.8;
            _mapOriginLabel.FontWeight = FontWeights.Medium;
            _mapOriginLabel.IsHitTestVisible = false;
            _txOriginLabel = new TranslateTransform(0.0, 0.0);
            _mapOriginLabel.RenderTransform = _txOriginLabel;

            _mapDestLabel = new TextBlock();
            _mapDestLabel.Text = "Хельсинки";
            _mapDestLabel.Foreground = BrushFromHex("#9AA0A8");
            _mapDestLabel.FontSize = 10.0;
            _mapDestLabel.FontWeight = FontWeights.SemiBold;
            _mapDestLabel.IsHitTestVisible = false;
            _txDestLabel = new TranslateTransform(0.0, 0.0);
            _mapDestLabel.RenderTransform = _txDestLabel;

            _mapCanvas.Children.Add(_mapWorldLayer);
            _mapCanvas.Children.Add(_mapArcGlowPath);
            _mapCanvas.Children.Add(_mapArcPath);
            _mapCanvas.Children.Add(_mapArcHeadPath);
            _mapCanvas.Children.Add(_mapArcTipHalo);
            _mapCanvas.Children.Add(_mapArcTipDot);
            _mapCanvas.Children.Add(_mapOriginRipple);
            _mapCanvas.Children.Add(_mapOriginRipple2);
            _mapCanvas.Children.Add(_mapDestRipple);
            _mapCanvas.Children.Add(_mapDestRipple2);
            _mapCanvas.Children.Add(_mapOriginHalo);
            _mapCanvas.Children.Add(_mapDestHalo);
            _mapCanvas.Children.Add(_mapOriginDot);
            _mapCanvas.Children.Add(_mapDestDot);
            _mapCanvas.Children.Add(_mapOriginLabel);
            _mapCanvas.Children.Add(_mapDestLabel);
            mapSurface.Children.Add(_mapCanvas);

            // Top-left live route overlay
            StackPanel routeOverlay = new StackPanel();
            routeOverlay.HorizontalAlignment = WpfHorizontalAlignment.Left;
            routeOverlay.VerticalAlignment = VerticalAlignment.Top;
            routeOverlay.Margin = new Thickness(16, 9, 16, 0);
            routeOverlay.Cursor = System.Windows.Input.Cursors.Hand;
            routeOverlay.MouseLeftButtonDown += delegate
            {
                RefreshOriginGeoAsync(true);
                if (_lastStatus != null)
                {
                    RefreshDestGeoAsync(true, _lastStatus.ActiveProfile, _lastStatus.ActiveProfileLabel, _lastStatus.ServerHost, _lastStatus.VpnEnabled);
                }
            };

            _mapRouteHeader = new TextBlock();
            _mapRouteHeader.Text = "Определяем \u2192 Хельсинки";
            _mapRouteHeader.Foreground = BrushFromHex("#DEDAD2");
            _mapRouteHeader.FontSize = 11.2;
            _mapRouteHeader.FontWeight = FontWeights.SemiBold;

            _mapOriginIpText = new TextBlock();
            _mapOriginIpText.Text = "Прямой маршрут";
            _mapOriginIpText.Foreground = BrushFromHex("#7E838C");
            _mapOriginIpText.FontSize = 9.8;
            _mapOriginIpText.Margin = new Thickness(0, 1, 0, 0);

            routeOverlay.Children.Add(_mapRouteHeader);
            routeOverlay.Children.Add(_mapOriginIpText);
            mapSurface.Children.Add(routeOverlay);

            // Subtle bottom fade into #181A1D ground
            Border mapBottomFade = new Border();
            mapBottomFade.Height = 32;
            mapBottomFade.VerticalAlignment = VerticalAlignment.Bottom;
            mapBottomFade.IsHitTestVisible = false;
            LinearGradientBrush fadeBrush = new LinearGradientBrush();
            fadeBrush.StartPoint = new System.Windows.Point(0.5, 0.0);
            fadeBrush.EndPoint = new System.Windows.Point(0.5, 1.0);
            fadeBrush.GradientStops.Add(new GradientStop(ColorFromHex("#00181A1D"), 0.0));
            fadeBrush.GradientStops.Add(new GradientStop(ColorFromHex("#FF181A1D"), 1.0));
            fadeBrush.Freeze();
            mapBottomFade.Background = fadeBrush;
            mapSurface.Children.Add(mapBottomFade);

            mapBg.Child = mapSurface;
            mapHeroWrap.Children.Add(mapBg);

            // Circular matte power button + orbital ring + confirmation wave seated on bottom seam of map
            _powerRingBgBrush = new SolidColorBrush(ColorFromHex("#202327"));
            _powerRingBorderBrush = new SolidColorBrush(ColorFromHex("#3A3F47"));
            _powerIconBrush = new SolidColorBrush(ColorFromHex("#8E9299"));
            _powerOrbitBrush = new SolidColorBrush(ColorFromHex("#C2A679"));
            _powerPulseBrush = new SolidColorBrush(ColorFromHex("#7C9E89"));

            Grid powerHost = new Grid();
            powerHost.Width = 84;
            powerHost.Height = 84;
            powerHost.HorizontalAlignment = WpfHorizontalAlignment.Center;
            powerHost.VerticalAlignment = VerticalAlignment.Bottom;
            powerHost.Margin = new Thickness(0, 0, 0, -13);
            powerHost.ClipToBounds = false;

            _powerPulseScale = new ScaleTransform(1.0, 1.0);
            _powerPulseRing = new Ellipse();
            _powerPulseRing.Width = 56;
            _powerPulseRing.Height = 56;
            _powerPulseRing.Stroke = _powerPulseBrush;
            _powerPulseRing.StrokeThickness = 1.6;
            _powerPulseRing.Opacity = 0.0;
            _powerPulseRing.IsHitTestVisible = false;
            _powerPulseRing.HorizontalAlignment = WpfHorizontalAlignment.Center;
            _powerPulseRing.VerticalAlignment = VerticalAlignment.Center;
            _powerPulseRing.RenderTransformOrigin = new System.Windows.Point(0.5, 0.5);
            _powerPulseRing.RenderTransform = _powerPulseScale;

            _powerOrbitRotate = new RotateTransform(0.0);
            _powerOrbitCanvas = new Canvas();
            _powerOrbitCanvas.Width = 68;
            _powerOrbitCanvas.Height = 68;
            _powerOrbitCanvas.Opacity = 0.0;
            _powerOrbitCanvas.IsHitTestVisible = false;
            _powerOrbitCanvas.HorizontalAlignment = WpfHorizontalAlignment.Center;
            _powerOrbitCanvas.VerticalAlignment = VerticalAlignment.Center;
            _powerOrbitCanvas.RenderTransformOrigin = new System.Windows.Point(0.5, 0.5);
            _powerOrbitCanvas.RenderTransform = _powerOrbitRotate;

            WpfPath orbitTrack = new WpfPath();
            Geometry orbitTrackGeom = Geometry.Parse("M 34,3 A 31,31 0 1 1 33.9,3");
            orbitTrackGeom.Freeze();
            orbitTrack.Data = orbitTrackGeom;
            orbitTrack.Stroke = BrushFromHex("#282C33");
            orbitTrack.StrokeThickness = 1.2;
            _powerOrbitCanvas.Children.Add(orbitTrack);

            WpfPath orbitMain = new WpfPath();
            Geometry orbitMainGeom = Geometry.Parse("M 34,3 A 31,31 0 0 1 61.9,20.8");
            orbitMainGeom.Freeze();
            orbitMain.Data = orbitMainGeom;
            orbitMain.Stroke = _powerOrbitBrush;
            orbitMain.StrokeThickness = 2.0;
            orbitMain.StrokeStartLineCap = PenLineCap.Round;
            orbitMain.StrokeEndLineCap = PenLineCap.Round;
            _powerOrbitCanvas.Children.Add(orbitMain);

            WpfPath orbitCounter = new WpfPath();
            Geometry orbitCounterGeom = Geometry.Parse("M 34,65 A 31,31 0 0 1 6.1,47.2");
            orbitCounterGeom.Freeze();
            orbitCounter.Data = orbitCounterGeom;
            orbitCounter.Stroke = _powerOrbitBrush;
            orbitCounter.StrokeThickness = 1.3;
            orbitCounter.Opacity = 0.28;
            orbitCounter.StrokeStartLineCap = PenLineCap.Round;
            orbitCounter.StrokeEndLineCap = PenLineCap.Round;
            _powerOrbitCanvas.Children.Add(orbitCounter);

            _powerBtnScale = new ScaleTransform(1.0, 1.0);
            _powerButton = new WpfButton();
            _powerButton.Template = powerDiscBtnTemplate;
            _powerButton.Width = 56;
            _powerButton.Height = 56;
            _powerButton.HorizontalAlignment = WpfHorizontalAlignment.Center;
            _powerButton.VerticalAlignment = VerticalAlignment.Center;
            _powerButton.ToolTip = "Включить VPN";
            _powerButton.Cursor = System.Windows.Input.Cursors.Hand;
            _powerButton.RenderTransformOrigin = new System.Windows.Point(0.5, 0.5);
            _powerButton.RenderTransform = _powerBtnScale;
            _powerButton.Click += PowerButton_Click;

            _powerRingBorder = new Border();
            _powerRingBorder.Width = 54;
            _powerRingBorder.Height = 54;
            _powerRingBorder.CornerRadius = new CornerRadius(27);
            _powerRingBorder.BorderThickness = new Thickness(2);
            _powerRingBorder.Background = _powerRingBgBrush;
            _powerRingBorder.BorderBrush = _powerRingBorderBrush;
            _powerRingBorder.SnapsToDevicePixels = true;

            Viewbox iconBox = new Viewbox();
            iconBox.Width = 20;
            iconBox.Height = 20;
            iconBox.HorizontalAlignment = WpfHorizontalAlignment.Center;
            iconBox.VerticalAlignment = VerticalAlignment.Center;

            Canvas powerCanvas = new Canvas();
            powerCanvas.Width = 40;
            powerCanvas.Height = 40;
            _powerIconPath = new WpfPath();
            Geometry powerGeom = Geometry.Parse("M 26.3,11.1 A 11,11 0 1 1 13.7,11.1 M 20,5.5 L 20,17.5");
            powerGeom.Freeze();
            _powerIconPath.Data = powerGeom;
            _powerIconPath.Stroke = _powerIconBrush;
            _powerIconPath.StrokeThickness = 3.2;
            _powerIconPath.StrokeStartLineCap = PenLineCap.Round;
            _powerIconPath.StrokeEndLineCap = PenLineCap.Round;
            powerCanvas.Children.Add(_powerIconPath);
            iconBox.Child = powerCanvas;
            _powerRingBorder.Child = iconBox;
            _powerButton.Content = _powerRingBorder;

            powerHost.Children.Add(_powerPulseRing);
            powerHost.Children.Add(_powerOrbitCanvas);
            powerHost.Children.Add(_powerButton);
            mapHeroWrap.Children.Add(powerHost);

            Grid.SetRow(mapHeroWrap, 0);
            homeGrid.Children.Add(mapHeroWrap);

            // Bottom Architectural Stack (flat hairlines, zero card nesting)
            StackPanel homeBody = new StackPanel();
            homeBody.Margin = new Thickness(18, 4, 18, 6);

            // A. Status & Quick Channel Selector
            Grid statusRowGrid = new Grid();
            statusRowGrid.Margin = new Thickness(0, 0, 0, 9);
            statusRowGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            statusRowGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

            StackPanel statusTextCol = new StackPanel();
            statusTextCol.VerticalAlignment = VerticalAlignment.Center;
            statusTextCol.Margin = new Thickness(0, 0, 8, 0);

            StackPanel statusTitleLine = new StackPanel();
            statusTitleLine.Orientation = WpfOrientation.Horizontal;
            statusTitleLine.VerticalAlignment = VerticalAlignment.Center;

            _heroStatusDotBrush = new SolidColorBrush(ColorFromHex("#5E626A"));
            _heroStatusDot = new Ellipse();
            _heroStatusDot.Width = 7.5;
            _heroStatusDot.Height = 7.5;
            _heroStatusDot.Fill = _heroStatusDotBrush;
            _heroStatusDot.Margin = new Thickness(0, 1, 7, 0);
            _heroStatusDot.VerticalAlignment = VerticalAlignment.Center;

            _statusTitle = new TextBlock();
            _statusTitle.Text = "Проверка...";
            _statusTitle.Foreground = BrushFromHex("#DEDAD2");
            _statusTitle.FontSize = 14.8;
            _statusTitle.FontWeight = FontWeights.SemiBold;
            _statusTitle.VerticalAlignment = VerticalAlignment.Center;

            statusTitleLine.Children.Add(_heroStatusDot);
            statusTitleLine.Children.Add(_statusTitle);

            _statusSub = new TextBlock();
            _statusSub.Text = "Подключение к локальному контроллеру";
            _statusSub.Foreground = BrushFromHex("#8E9299");
            _statusSub.FontSize = 10.8;
            _statusSub.Margin = new Thickness(0, 2, 0, 0);
            _statusSub.TextTrimming = TextTrimming.CharacterEllipsis;

            statusTextCol.Children.Add(statusTitleLine);
            statusTextCol.Children.Add(_statusSub);
            Grid.SetColumn(statusTextCol, 0);

            StackPanel statusRightWrap = new StackPanel();
            statusRightWrap.Orientation = WpfOrientation.Horizontal;
            statusRightWrap.VerticalAlignment = VerticalAlignment.Center;

            _pingPill = new Border();
            _pingPill.Background = BrushFromHex("#202327");
            _pingPill.BorderBrush = BrushFromHex("#282B30");
            _pingPill.BorderThickness = new Thickness(1);
            _pingPill.CornerRadius = new CornerRadius(8);
            _pingPill.Padding = new Thickness(7, 3, 7, 3);
            _pingPill.VerticalAlignment = VerticalAlignment.Center;

            _pingText = new TextBlock();
            _pingText.Text = "\u2014";
            _pingText.Foreground = BrushFromHex("#8E9299");
            _pingText.FontSize = 10.6;
            _pingText.FontWeight = FontWeights.SemiBold;
            _pingPill.Child = _pingText;

            _homeChannelBtnText = new TextBlock();
            _homeChannelBtnText.Text = "Авто \u25BE";
            _homeChannelBtnText.Foreground = BrushFromHex("#DEDAD2");
            _homeChannelBtnText.FontSize = 10.6;
            _homeChannelBtnText.FontWeight = FontWeights.Medium;

            _homeChannelBtn = new WpfButton();
            _homeChannelBtn.Template = _flatBtnTemplate;
            _homeChannelBtn.FocusVisualStyle = null;
            _homeChannelBtn.Content = _homeChannelBtnText;
            _homeChannelBtn.Background = BrushFromHex("#202327");
            _homeChannelBtn.BorderBrush = BrushFromHex("#2E333B");
            _homeChannelBtn.BorderThickness = new Thickness(1);
            _homeChannelBtn.Padding = new Thickness(8, 3.5, 8, 3.5);
            _homeChannelBtn.Margin = new Thickness(6, 0, 0, 0);
            _homeChannelBtn.VerticalAlignment = VerticalAlignment.Center;
            _homeChannelBtn.ToolTip = "Выбрать канал или проверить скорость всех каналов";
            _homeChannelBtn.Cursor = System.Windows.Input.Cursors.Hand;
            _homeChannelBtn.Click += ProfileBtn_Click;

            statusRightWrap.Children.Add(_pingPill);
            statusRightWrap.Children.Add(_homeChannelBtn);
            Grid.SetColumn(statusRightWrap, 1);

            statusRowGrid.Children.Add(statusTextCol);
            statusRowGrid.Children.Add(statusRightWrap);
            homeBody.Children.Add(statusRowGrid);

            Border homeHair1 = new Border();
            homeHair1.Height = 1;
            homeHair1.Background = BrushFromHex("#26292E");
            homeBody.Children.Add(homeHair1);

            // B. Borderless 3-column Telemetry Strip
            Grid metricGrid = new Grid();
            metricGrid.Margin = new Thickness(0, 8, 0, 8);
            metricGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1.15, GridUnitType.Star) });
            metricGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1) });
            metricGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(0.95, GridUnitType.Star) });
            metricGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1) });
            metricGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(0.95, GridUnitType.Star) });

            Grid speedCell = CreateFlatTelemetryCell("СКОРОСТЬ", out _trafficSpeedText);
            _trafficSpeedText.Text = "\u2193 0 Кбит/с\n\u2191 0 Кбит/с";
            _trafficSpeedText.Foreground = BrushFromHex("#8E9299");
            _trafficSpeedText.FontSize = 10.2;
            _trafficSpeedText.LineHeight = 12.5;
            _trafficSpeedText.LineStackingStrategy = LineStackingStrategy.BlockLineHeight;
            _trafficSpeedText.TextAlignment = TextAlignment.Center;
            _trafficSpeedText.Margin = new Thickness(0, 2, 0, 0);
            Grid.SetColumn(speedCell, 0);

            Border mSep1 = new Border { Width = 1, Background = BrushFromHex("#24272C"), Margin = new Thickness(0, 3, 0, 3) };
            Grid.SetColumn(mSep1, 1);

            Grid trafficCell = CreateFlatTelemetryCell("ТРАФИК", out _trafficTotalText);
            _trafficTotalText.Text = "0 МБ";
            _trafficTotalText.Foreground = BrushFromHex("#DEDAD2");
            Grid.SetColumn(trafficCell, 2);

            Border mSep2 = new Border { Width = 1, Background = BrushFromHex("#24272C"), Margin = new Thickness(0, 3, 0, 3) };
            Grid.SetColumn(mSep2, 3);

            Grid uptimeCell = CreateFlatTelemetryCell("ВРЕМЯ", out _uptimeText);
            _uptimeText.Text = "\u2014";
            _uptimeText.Foreground = BrushFromHex("#DEDAD2");
            Grid.SetColumn(uptimeCell, 4);

            metricGrid.Children.Add(speedCell);
            metricGrid.Children.Add(mSep1);
            metricGrid.Children.Add(trafficCell);
            metricGrid.Children.Add(mSep2);
            metricGrid.Children.Add(uptimeCell);
            homeBody.Children.Add(metricGrid);

            Border homeHair2 = new Border();
            homeHair2.Height = 1;
            homeHair2.Background = BrushFromHex("#26292E");
            homeBody.Children.Add(homeHair2);

            // C. Flat Routing Rows
            Grid fullVpnRow = new Grid();
            fullVpnRow.Margin = new Thickness(0, 7, 0, 7);
            fullVpnRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            fullVpnRow.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

            TextBlock fullVpnLbl = new TextBlock();
            fullVpnLbl.Text = "Полный VPN (все приложения)";
            fullVpnLbl.Foreground = BrushFromHex("#DEDAD2");
            fullVpnLbl.FontSize = 11.8;
            fullVpnLbl.VerticalAlignment = VerticalAlignment.Center;
            fullVpnLbl.ToolTip = "Весь трафик Windows, игр и программ через VPN (локальная сеть, localhost и AI Unlocker остаются напрямую)";
            Grid.SetColumn(fullVpnLbl, 0);

            _swFullVpn = new WpfCheckBox();
            _swFullVpn.Template = _switchTemplate;
            _swFullVpn.VerticalAlignment = VerticalAlignment.Center;
            Grid.SetColumn(_swFullVpn, 1);

            fullVpnRow.Children.Add(fullVpnLbl);
            fullVpnRow.Children.Add(_swFullVpn);
            homeBody.Children.Add(fullVpnRow);

            Border homeHair2b = new Border();
            homeHair2b.Height = 1;
            homeHair2b.Background = BrushFromHex("#23262B");
            homeBody.Children.Add(homeHair2b);

            Grid bypassRow = new Grid();
            bypassRow.Margin = new Thickness(0, 7, 0, 7);
            bypassRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            bypassRow.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

            TextBlock bypassLbl = new TextBlock();
            bypassLbl.Text = "Сайты РФ напрямую";
            bypassLbl.Foreground = BrushFromHex("#DEDAD2");
            bypassLbl.FontSize = 11.8;
            bypassLbl.VerticalAlignment = VerticalAlignment.Center;
            bypassLbl.ToolTip = "Ozon, банки, Госуслуги, .ru и .рф идут без VPN. Отключите, если нужен зарубежный IP на таких сайтах.";
            Grid.SetColumn(bypassLbl, 0);

            _swBypassRu = new WpfCheckBox();
            _swBypassRu.Template = _switchTemplate;
            _swBypassRu.VerticalAlignment = VerticalAlignment.Center;
            Grid.SetColumn(_swBypassRu, 1);

            bypassRow.Children.Add(bypassLbl);
            bypassRow.Children.Add(_swBypassRu);
            homeBody.Children.Add(bypassRow);

            Border homeHair3 = new Border();
            homeHair3.Height = 1;
            homeHair3.Background = BrushFromHex("#23262B");
            homeBody.Children.Add(homeHair3);

            Grid gamesRow = new Grid();
            gamesRow.Margin = new Thickness(0, 7, 0, 8);
            gamesRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            gamesRow.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

            _gamesLbl = new TextBlock();
            _gamesLbl.Text = "Игры напрямую";
            _gamesLbl.Foreground = BrushFromHex("#8E9299");
            _gamesLbl.FontSize = 11.4;
            _gamesLbl.VerticalAlignment = VerticalAlignment.Center;
            _gamesLbl.ToolTip = "В сплит-режиме игры идут напрямую; в «Полном VPN» весь трафик идёт через туннель";
            Grid.SetColumn(_gamesLbl, 0);

            _gamesBadge = new Border();
            _gamesBadge.Background = BrushFromHex("#202327");
            _gamesBadge.CornerRadius = new CornerRadius(7);
            _gamesBadge.Padding = new Thickness(7.5, 2, 7.5, 2);
            _gamesBadge.VerticalAlignment = VerticalAlignment.Center;
            _gamesBadgeText = new TextBlock();
            _gamesBadgeText.Text = "...";
            _gamesBadgeText.Foreground = BrushFromHex("#8E9299");
            _gamesBadgeText.FontSize = 10.2;
            _gamesBadgeText.FontWeight = FontWeights.SemiBold;
            _gamesBadge.Child = _gamesBadgeText;
            Grid.SetColumn(_gamesBadge, 1);

            gamesRow.Children.Add(_gamesLbl);
            gamesRow.Children.Add(_gamesBadge);
            homeBody.Children.Add(gamesRow);

            // D. Quiet Primary Action Row
            Grid actionGrid = new Grid();
            actionGrid.Margin = new Thickness(0, 2, 0, 0);
            actionGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            actionGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(8) });
            actionGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });

            _diagBtn = CreateBottomButton("Проверить IP", _flatBtnTemplate);
            _diagBtn.Click += DiagBtn_Click;
            Grid.SetColumn(_diagBtn, 0);

            _reconnectBtn = CreateBottomButton("Переподключить", _flatBtnTemplate);
            _reconnectBtn.Click += ReconnectBtn_Click;
            Grid.SetColumn(_reconnectBtn, 2);

            actionGrid.Children.Add(_diagBtn);
            actionGrid.Children.Add(_reconnectBtn);
            homeBody.Children.Add(actionGrid);

            ScrollViewer homeScroll = new ScrollViewer();
            homeScroll.VerticalScrollBarVisibility = ScrollBarVisibility.Auto;
            homeScroll.HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled;
            ApplyMatteScrollBarStyle(homeScroll);
            homeScroll.Content = homeBody;

            Grid.SetRow(homeScroll, 1);
            homeGrid.Children.Add(homeScroll);

            _tabHomePanel = homeGrid;
            tabHost.Children.Add(_tabHomePanel);

            // --- TAB 1: APPS ---
            _tabAppsScale = new ScaleTransform(1.0, 1.0);
            _tabAppsTranslate = new TranslateTransform(0, 0);
            TransformGroup appsTxGroup = new TransformGroup();
            appsTxGroup.Children.Add(_tabAppsScale);
            appsTxGroup.Children.Add(_tabAppsTranslate);
            Grid appsPanel = new Grid();
            appsPanel.Margin = new Thickness(16, 4, 16, 6);
            appsPanel.RenderTransformOrigin = new System.Windows.Point(0.5, 0.45);
            appsPanel.RenderTransform = appsTxGroup;
            appsPanel.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
            appsPanel.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) });

            Grid appsHdr = new Grid();
            appsHdr.Margin = new Thickness(0, 0, 0, 8);
            appsHdr.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            appsHdr.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

            StackPanel appsTitleGroup = new StackPanel();
            appsTitleGroup.Orientation = WpfOrientation.Horizontal;
            appsTitleGroup.VerticalAlignment = VerticalAlignment.Center;

            TextBlock appsTitle = new TextBlock();
            appsTitle.Text = "Через VPN";
            appsTitle.Foreground = BrushFromHex("#DEDAD2");
            appsTitle.FontSize = 12.6;
            appsTitle.FontWeight = FontWeights.SemiBold;
            appsTitle.VerticalAlignment = VerticalAlignment.Center;

            Border countPill = new Border();
            countPill.Background = BrushFromHex("#202327");
            countPill.BorderBrush = BrushFromHex("#2C3036");
            countPill.BorderThickness = new Thickness(1);
            countPill.CornerRadius = new CornerRadius(8);
            countPill.Padding = new Thickness(7, 1.5, 7, 1.5);
            countPill.Margin = new Thickness(7, 0, 0, 0);
            countPill.VerticalAlignment = VerticalAlignment.Center;
            _appsCountText = new TextBlock();
            _appsCountText.Text = "0";
            _appsCountText.Foreground = BrushFromHex("#8E9299");
            _appsCountText.FontSize = 10.2;
            _appsCountText.FontWeight = FontWeights.SemiBold;
            countPill.Child = _appsCountText;

            appsTitleGroup.Children.Add(appsTitle);
            appsTitleGroup.Children.Add(countPill);
            Grid.SetColumn(appsTitleGroup, 0);

            StackPanel appsBtnGroup = new StackPanel();
            appsBtnGroup.Orientation = WpfOrientation.Horizontal;
            appsBtnGroup.VerticalAlignment = VerticalAlignment.Center;

            _rescanBrowsersBtn = new WpfButton();
            _rescanBrowsersBtn.Template = _flatBtnTemplate;
            _rescanBrowsersBtn.Content = new TextBlock { Text = "\u21BB Найти", Foreground = BrushFromHex("#DEDAD2"), FontSize = 11, FontWeight = FontWeights.Medium };
            _rescanBrowsersBtn.Background = BrushFromHex("#202327");
            _rescanBrowsersBtn.BorderBrush = BrushFromHex("#2E333B");
            _rescanBrowsersBtn.BorderThickness = new Thickness(1);
            _rescanBrowsersBtn.Padding = new Thickness(9, 4.5, 9, 4.5);
            _rescanBrowsersBtn.Margin = new Thickness(0, 0, 6, 0);
            _rescanBrowsersBtn.ToolTip = "Найти установленные браузеры и программы (Discord, Serein, Spotify, Telegram) и скрыть удалённые";
            _rescanBrowsersBtn.Cursor = System.Windows.Input.Cursors.Hand;
            _rescanBrowsersBtn.Click += RescanBrowsersBtn_Click;

            _addAppBtn = new WpfButton();
            _addAppBtn.Template = _flatBtnTemplate;
            _addAppBtn.Content = new TextBlock { Text = "+ Добавить", Foreground = BrushFromHex("#A8C4B2"), FontSize = 11, FontWeight = FontWeights.SemiBold };
            _addAppBtn.Background = BrushFromHex("#202B25");
            _addAppBtn.BorderBrush = BrushFromHex("#3B5244");
            _addAppBtn.BorderThickness = new Thickness(1);
            _addAppBtn.Padding = new Thickness(9, 4.5, 9, 4.5);
            _addAppBtn.Cursor = System.Windows.Input.Cursors.Hand;
            _addAppBtn.Click += AddAppBtn_Click;

            appsBtnGroup.Children.Add(_rescanBrowsersBtn);
            appsBtnGroup.Children.Add(_addAppBtn);
            Grid.SetColumn(appsBtnGroup, 1);

            appsHdr.Children.Add(appsTitleGroup);
            appsHdr.Children.Add(appsBtnGroup);
            Grid.SetRow(appsHdr, 0);
            appsPanel.Children.Add(appsHdr);

            Border appsListCard = CreateGlassCardBorder(12, new Thickness(10, 6, 6, 6));

            ScrollViewer appsScroll = new ScrollViewer();
            appsScroll.VerticalScrollBarVisibility = ScrollBarVisibility.Auto;
            appsScroll.HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled;
            ApplyMatteScrollBarStyle(appsScroll);

            _appsListStack = new StackPanel();
            _appsListStack.Margin = new Thickness(0, 0, 4, 0);
            appsScroll.Content = _appsListStack;
            appsListCard.Child = appsScroll;
            Grid.SetRow(appsListCard, 1);
            appsPanel.Children.Add(appsListCard);

            _tabAppsPanel = appsPanel;
            _tabAppsPanel.Visibility = Visibility.Collapsed;
            tabHost.Children.Add(_tabAppsPanel);

            // --- TAB 2: SETTINGS ---
            _tabSettingsScale = new ScaleTransform(1.0, 1.0);
            _tabSettingsTranslate = new TranslateTransform(0, 0);
            TransformGroup settingsTxGroup = new TransformGroup();
            settingsTxGroup.Children.Add(_tabSettingsScale);
            settingsTxGroup.Children.Add(_tabSettingsTranslate);
            ScrollViewer settingsScroll = new ScrollViewer();
            settingsScroll.Margin = new Thickness(16, 4, 16, 6);
            settingsScroll.VerticalScrollBarVisibility = ScrollBarVisibility.Auto;
            settingsScroll.HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled;
            settingsScroll.RenderTransformOrigin = new System.Windows.Point(0.5, 0.45);
            settingsScroll.RenderTransform = settingsTxGroup;
            StackPanel settingsPanel = new StackPanel();
            settingsScroll.Content = settingsPanel;

            Border settingsCard = CreateGlassCardBorder(12, new Thickness(12, 2, 12, 2));

            StackPanel settingsStack = new StackPanel();

            // Row 1: Domain Exceptions
            Grid domRow = new Grid();
            domRow.Margin = new Thickness(0, 6, 0, 6);
            domRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            domRow.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

            StackPanel domTextCol = new StackPanel();
            domTextCol.VerticalAlignment = VerticalAlignment.Center;
            domTextCol.Margin = new Thickness(0, 0, 8, 0);
            TextBlock domTitle = new TextBlock();
            domTitle.Text = "Исключения доменов";
            domTitle.Foreground = BrushFromHex("#DEDAD2");
            domTitle.FontSize = 11.8;
            domTitle.FontWeight = FontWeights.Medium;
            TextBlock domSub = new TextBlock();
            domSub.Text = "Свои сайты напрямую или через VPN";
            domSub.Foreground = BrushFromHex("#8E9299");
            domSub.FontSize = 10.1;
            domSub.Margin = new Thickness(0, 1, 0, 0);
            domTextCol.Children.Add(domTitle);
            domTextCol.Children.Add(domSub);
            Grid.SetColumn(domTextCol, 0);

            _domainsBtnText = new TextBlock();
            _domainsBtnText.Text = "Настроить";
            _domainsBtnText.Foreground = BrushFromHex("#DEDAD2");
            _domainsBtnText.FontSize = 11;
            _domainsBtnText.FontWeight = FontWeights.Medium;

            _domainsBtn = new WpfButton();
            _domainsBtn.Template = _flatBtnTemplate;
            _domainsBtn.Content = _domainsBtnText;
            _domainsBtn.Background = BrushFromHex("#272B31");
            _domainsBtn.BorderBrush = BrushFromHex("#353A42");
            _domainsBtn.BorderThickness = new Thickness(1);
            _domainsBtn.Padding = new Thickness(10, 4.5, 10, 4.5);
            _domainsBtn.VerticalAlignment = VerticalAlignment.Center;
            _domainsBtn.ToolTip = "Настроить свои домены напрямую или через VPN";
            _domainsBtn.Cursor = System.Windows.Input.Cursors.Hand;
            _domainsBtn.Click += DomainsBtn_Click;
            Grid.SetColumn(_domainsBtn, 1);

            domRow.Children.Add(domTextCol);
            domRow.Children.Add(_domainsBtn);
            settingsStack.Children.Add(domRow);

            Border divSubs = new Border();
            divSubs.Height = 1;
            divSubs.Background = BrushFromHex("#282B30");
            settingsStack.Children.Add(divSubs);

            Grid subsRow = new Grid();
            subsRow.Margin = new Thickness(0, 6, 0, 6);
            subsRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            subsRow.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

            StackPanel subsTextCol = new StackPanel();
            subsTextCol.VerticalAlignment = VerticalAlignment.Center;
            subsTextCol.Margin = new Thickness(0, 0, 8, 0);
            TextBlock subsTitle = new TextBlock();
            subsTitle.Text = "Подписки VPN";
            subsTitle.Foreground = BrushFromHex("#DEDAD2");
            subsTitle.FontSize = 11.8;
            subsTitle.FontWeight = FontWeights.Medium;
            TextBlock subsSub = new TextBlock();
            subsSub.Text = "Сторонние серверы (VLESS / Trojan / Hy2) с фильтрацией РФ";
            subsSub.Foreground = BrushFromHex("#8E9299");
            subsSub.FontSize = 10.1;
            subsSub.Margin = new Thickness(0, 1, 0, 0);
            subsTextCol.Children.Add(subsTitle);
            subsTextCol.Children.Add(subsSub);
            Grid.SetColumn(subsTextCol, 0);

            _subsBtnText = new TextBlock();
            _subsBtnText.Text = "Настроить";
            _subsBtnText.Foreground = BrushFromHex("#DEDAD2");
            _subsBtnText.FontSize = 11;
            _subsBtnText.FontWeight = FontWeights.Medium;

            _subsBtn = new WpfButton();
            _subsBtn.Template = _flatBtnTemplate;
            _subsBtn.Content = _subsBtnText;
            _subsBtn.Background = BrushFromHex("#272B31");
            _subsBtn.BorderBrush = BrushFromHex("#353A42");
            _subsBtn.BorderThickness = new Thickness(1);
            _subsBtn.Padding = new Thickness(10, 4.5, 10, 4.5);
            _subsBtn.VerticalAlignment = VerticalAlignment.Center;
            _subsBtn.ToolTip = "Добавить подписки и удалить лишние или российские серверы";
            _subsBtn.Cursor = System.Windows.Input.Cursors.Hand;
            _subsBtn.Click += SubsBtn_Click;
            Grid.SetColumn(_subsBtn, 1);

            subsRow.Children.Add(subsTextCol);
            subsRow.Children.Add(_subsBtn);
            settingsStack.Children.Add(subsRow);

            // Row 3, 4, 5 & 6: AI Proxy + Autostart + Minimize to Tray + Global Hotkey
            _swAiProxy = CreateSettingSwitchRow(settingsStack, "Прокси для AI Unlocker", "127.0.0.1:10892 \u2014 независимый, не рвётся при смене серверов", _switchTemplate, true);
            _swAutostart = CreateSettingSwitchRow(settingsStack, "Автозагрузка с Windows", "Старт в трей и VPN при входе", _switchTemplate, true);
            _swMinToTray = CreateSettingSwitchRow(settingsStack, "Сворачивать в трей", "Оставлять иконку рядом с часами", _switchTemplate, true);
            _swHotkey = CreateSettingSwitchRow(settingsStack, "Горячая клавиша", "Ctrl+Alt+V \u2014 вкл/выкл VPN", _switchTemplate, true);

            settingsCard.Child = settingsStack;
            settingsPanel.Children.Add(settingsCard);

            // Tools Card (2x4)
            Border toolsCard = CreateGlassCardBorder(12, new Thickness(12, 8, 12, 8));
            toolsCard.Margin = new Thickness(0, 7, 0, 0);

            StackPanel toolsStack = new StackPanel();
            TextBlock toolsTitle = new TextBlock();
            toolsTitle.Text = "Инструменты";
            toolsTitle.Foreground = BrushFromHex("#8E9299");
            toolsTitle.FontSize = 10.6;
            toolsTitle.FontWeight = FontWeights.SemiBold;
            toolsTitle.Margin = new Thickness(0, 0, 0, 6);
            toolsStack.Children.Add(toolsTitle);

            Grid utilGrid = new Grid();
            utilGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            utilGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(7) });
            utilGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            utilGrid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
            utilGrid.RowDefinitions.Add(new RowDefinition { Height = new GridLength(6) });
            utilGrid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
            utilGrid.RowDefinitions.Add(new RowDefinition { Height = new GridLength(6) });
            utilGrid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
            utilGrid.RowDefinitions.Add(new RowDefinition { Height = new GridLength(6) });
            utilGrid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });

            _leakCheckBtn = CreateCompactBottomButton("IP и утечки", _flatBtnTemplate);
            _leakCheckBtn.ToolTip = "Проверить внешний IP, прямой IP (обход РФ), DoH, IPv6 и свежесть баз РФ";
            _leakCheckBtn.Click += LeakCheckBtn_Click;
            Grid.SetRow(_leakCheckBtn, 0);
            Grid.SetColumn(_leakCheckBtn, 0);

            _geodataBtn = CreateCompactBottomButton("Базы РФ", _flatBtnTemplate);
            _geodataBtn.ToolTip = "Скачать и применить свежие списки geosite.dat и geoip.dat через VPN";
            _geodataBtn.Click += GeodataBtn_Click;
            Grid.SetRow(_geodataBtn, 0);
            Grid.SetColumn(_geodataBtn, 2);

            _copyProxyBtn = CreateCompactBottomButton("Прокси \u25BE", _flatBtnTemplate);
            _copyProxyBtn.ToolTip = "Скопировать AI-прокси (:10892), HTTP (:10813) или SOCKS5 (:10808)";
            _copyProxyBtn.Click += CopyProxyBtn_Click;
            Grid.SetRow(_copyProxyBtn, 2);
            Grid.SetColumn(_copyProxyBtn, 0);

            _copyReportBtn = CreateCompactBottomButton("Скопировать отчёт", _flatBtnTemplate);
            _copyReportBtn.ToolTip = "Скопировать безопасный диагностический отчёт в буфер";
            _copyReportBtn.Click += CopyReportBtn_Click;
            Grid.SetRow(_copyReportBtn, 2);
            Grid.SetColumn(_copyReportBtn, 2);

            _logsBtn = CreateCompactBottomButton("Открыть логи", _flatBtnTemplate);
            _logsBtn.Click += LogsBtn_Click;
            Grid.SetRow(_logsBtn, 4);
            Grid.SetColumn(_logsBtn, 0);

            _updateBtn = CreateCompactBottomButton("Обновить", _flatBtnTemplate);
            _updateBtn.ToolTip = "Скачать и установить обновление с GitHub";
            _updateBtn.Click += UpdateBtn_Click;
            Grid.SetRow(_updateBtn, 4);
            Grid.SetColumn(_updateBtn, 2);

            _repairBtn = CreateCompactBottomButton("Починить службу", _flatBtnTemplate);
            _repairBtn.ToolTip = "Сбросить зависшие правила NRPT/DNS, политики браузеров и перезапустить VPN-службу";
            _repairBtn.Click += RepairBtn_Click;
            Grid.SetRow(_repairBtn, 6);
            Grid.SetColumn(_repairBtn, 0);

            _uninstallBtn = CreateCompactBottomButton("Удалить VPN", _flatBtnTemplate);
            _uninstallBtn.Background = BrushFromHex("#281D1D");
            _uninstallBtn.BorderBrush = BrushFromHex("#523634");
            TextBlock uninstTb = _uninstallBtn.Content as TextBlock;
            if (uninstTb != null) uninstTb.Foreground = BrushFromHex("#D4A19C");
            _uninstallBtn.ToolTip = "Полностью удалить UnityMesh VPN, службу, Wintun, NRPT и все настройки прокси";
            _uninstallBtn.Click += UninstallBtn_Click;
            Grid.SetRow(_uninstallBtn, 6);
            Grid.SetColumn(_uninstallBtn, 2);

            utilGrid.Children.Add(_leakCheckBtn);
            utilGrid.Children.Add(_geodataBtn);
            utilGrid.Children.Add(_copyProxyBtn);
            utilGrid.Children.Add(_copyReportBtn);
            utilGrid.Children.Add(_logsBtn);
            utilGrid.Children.Add(_updateBtn);
            utilGrid.Children.Add(_repairBtn);
            utilGrid.Children.Add(_uninstallBtn);
            toolsStack.Children.Add(utilGrid);
            toolsCard.Child = toolsStack;
            settingsPanel.Children.Add(toolsCard);

            TextBlock settingsNote = new TextBlock();
            settingsNote.Text = "Арина иди нахуй";
            settingsNote.Foreground = BrushFromHex("#7E838C");
            settingsNote.FontSize = 11.6;
            settingsNote.FontWeight = FontWeights.SemiBold;
            settingsNote.HorizontalAlignment = WpfHorizontalAlignment.Center;
            settingsNote.Margin = new Thickness(0, 8, 0, 0);
            settingsPanel.Children.Add(settingsNote);

            _tabSettingsPanel = settingsScroll;
            _tabSettingsPanel.Visibility = Visibility.Collapsed;
            tabHost.Children.Add(_tabSettingsPanel);

            rootGrid.Children.Add(tabHost);

            // 4. Shared Footer Status Line
            StackPanel footerStack = new StackPanel();
            footerStack.Margin = new Thickness(16, 0, 16, 5);
            Border footerDiv = new Border();
            footerDiv.Height = 1;
            footerDiv.Background = BrushFromHex("#24272C");
            footerDiv.Margin = new Thickness(0, 2, 0, 5);
            footerStack.Children.Add(footerDiv);

            _diagText = new TextBlock();
            _diagText.Text = "Готов к работе \u2022 Нажмите \u00abПроверить IP\u00bb для замера";
            _diagText.Foreground = BrushFromHex("#8E9299");
            _diagText.FontSize = 10.4;
            _diagText.TextTrimming = TextTrimming.CharacterEllipsis;
            footerStack.Children.Add(_diagText);

            Grid.SetRow(footerStack, 3);
            rootGrid.Children.Add(footerStack);

            // 5. Restrained Bottom Navigation Bar
            Border navBarBorder = new Border();
            navBarBorder.Background = BrushFromHex("#15171A");
            navBarBorder.BorderBrush = BrushFromHex("#282B30");
            navBarBorder.BorderThickness = new Thickness(0, 1, 0, 0);
            navBarBorder.Padding = new Thickness(12, 0, 12, 6);

            _tabGrid = new Grid();
            _tabGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1.0, GridUnitType.Star) });
            _tabGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1.0, GridUnitType.Star) });
            _tabGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1.0, GridUnitType.Star) });

            _tabIndicatorScale = new ScaleTransform(1.0, 1.0);
            _tabIndicatorTranslate = new TranslateTransform(0, 0);
            TransformGroup tabIndTx = new TransformGroup();
            tabIndTx.Children.Add(_tabIndicatorScale);
            tabIndTx.Children.Add(_tabIndicatorTranslate);

            _tabPillHost = new Grid();
            _tabPillHost.Width = 116;
            _tabPillHost.HorizontalAlignment = WpfHorizontalAlignment.Left;
            _tabPillHost.VerticalAlignment = VerticalAlignment.Stretch;
            _tabPillHost.IsHitTestVisible = false;
            _tabPillHost.RenderTransformOrigin = new System.Windows.Point(0.5, 0.5);
            _tabPillHost.RenderTransform = tabIndTx;

            Border tabPillBg = new Border();
            tabPillBg.Background = BrushFromHex("#20242B");
            tabPillBg.BorderBrush = BrushFromHex("#303641");
            tabPillBg.BorderThickness = new Thickness(1);
            tabPillBg.CornerRadius = new CornerRadius(9);
            tabPillBg.Margin = new Thickness(4, 3, 4, 2);

            _tabIndicator = new Border();
            _tabIndicator.Background = BrushFromHex("#7C9E89");
            _tabIndicator.Height = 2.5;
            _tabIndicator.Width = 28;
            _tabIndicator.CornerRadius = new CornerRadius(1.25);
            _tabIndicator.HorizontalAlignment = WpfHorizontalAlignment.Center;
            _tabIndicator.VerticalAlignment = VerticalAlignment.Bottom;
            _tabIndicator.Margin = new Thickness(0, 0, 0, 2.5);

            _tabPillHost.Children.Add(tabPillBg);
            _tabPillHost.Children.Add(_tabIndicator);
            Grid.SetColumn(_tabPillHost, 0);
            Grid.SetColumnSpan(_tabPillHost, 3);
            _tabGrid.Children.Add(_tabPillHost);

            _tabHomeTextBrush = new SolidColorBrush(ColorFromHex("#DEDAD2"));
            _tabHomeText = new TextBlock { Text = "Туннель", FontSize = 11.4, Foreground = _tabHomeTextBrush };
            _tabHomeBtn = CreateTabButton(_tabHomeText, 0);
            Grid.SetColumn(_tabHomeBtn, 0);

            _tabAppsTextBrush = new SolidColorBrush(ColorFromHex("#6E7278"));
            _tabAppsText = new TextBlock { Text = "Программы", FontSize = 11.4, Foreground = _tabAppsTextBrush };
            _tabAppsBtn = CreateTabButton(_tabAppsText, 1);
            Grid.SetColumn(_tabAppsBtn, 1);

            _tabSettingsTextBrush = new SolidColorBrush(ColorFromHex("#6E7278"));
            _tabSettingsText = new TextBlock { Text = "Настройки", FontSize = 11.4, Foreground = _tabSettingsTextBrush };
            _tabSettingsBtn = CreateTabButton(_tabSettingsText, 2);
            Grid.SetColumn(_tabSettingsBtn, 2);

            _tabGrid.Children.Add(_tabHomeBtn);
            _tabGrid.Children.Add(_tabAppsBtn);
            _tabGrid.Children.Add(_tabSettingsBtn);
            _tabGrid.SizeChanged += delegate { UpdateTabIndicator(_activeTabIndex, false); };

            navBarBorder.Child = _tabGrid;
            Grid.SetRow(navBarBorder, 4);
            rootGrid.Children.Add(navBarBorder);

            _cachedRegAutostart = IsRegistryAutostartEnabled();
            _updatingUi = true;
            _swFullVpn.IsChecked = false;
            _swBypassRu.IsChecked = true;
            _swAiProxy.IsChecked = true;
            _swAutostart.IsChecked = _cachedRegAutostart;
            _swMinToTray.IsChecked = _minimizeToTray;
            _swHotkey.IsChecked = _hotkeyEnabled;
            _updatingUi = false;

            _swFullVpn.Checked += SwFullVpn_Changed;
            _swFullVpn.Unchecked += SwFullVpn_Changed;
            _swBypassRu.Checked += SwBypassRu_Changed;
            _swBypassRu.Unchecked += SwBypassRu_Changed;
            _swAiProxy.Checked += SwAiProxy_Changed;
            _swAiProxy.Unchecked += SwAiProxy_Changed;
            _swAutostart.Checked += SwAutostart_Changed;
            _swAutostart.Unchecked += SwAutostart_Changed;
            _swMinToTray.Checked += SwMinToTray_Changed;
            _swMinToTray.Unchecked += SwMinToTray_Changed;
            _swHotkey.Checked += SwHotkey_Changed;
            _swHotkey.Unchecked += SwHotkey_Changed;

            SelectTab(0);
            RenderRouteMap();

            // 6. In-window animated Popover host (backdrop + spring card + gliding hover pill)
            _popoverLayer = new Grid();
            _popoverLayer.Visibility = Visibility.Collapsed;
            Panel.SetZIndex(_popoverLayer, 90);
            Grid.SetRow(_popoverLayer, 0);
            Grid.SetRowSpan(_popoverLayer, 5);

            _popoverBackdrop = new Border();
            _popoverBackdrop.Background = BrushFromHex("#660B0D10");
            _popoverBackdrop.Opacity = 0.0;
            _popoverBackdrop.MouseLeftButtonDown += delegate(object s, MouseButtonEventArgs e)
            {
                e.Handled = true;
                ClosePopover(true);
            };
            _popoverLayer.Children.Add(_popoverBackdrop);

            _popoverCanvas = new Canvas();
            _popoverCanvas.Background = WpfBrushes.Transparent;
            _popoverCanvas.MouseLeftButtonDown += delegate(object s, MouseButtonEventArgs e)
            {
                if (e.Source == _popoverCanvas)
                {
                    e.Handled = true;
                    ClosePopover(true);
                }
            };

            _popoverScale = new ScaleTransform(1.0, 1.0);
            _popoverTranslate = new TranslateTransform(0.0, 0.0);
            TransformGroup popTxGroup = new TransformGroup();
            popTxGroup.Children.Add(_popoverScale);
            popTxGroup.Children.Add(_popoverTranslate);

            _popoverCard = new Border();
            _popoverCard.Background = BrushFromHex("#1B1E24");
            _popoverCard.BorderBrush = BrushFromHex("#323842");
            _popoverCard.BorderThickness = new Thickness(1);
            _popoverCard.CornerRadius = new CornerRadius(14);
            _popoverCard.Padding = new Thickness(5);
            _popoverCard.MinWidth = 248;
            _popoverCard.MaxWidth = 332;
            _popoverCard.SnapsToDevicePixels = true;
            _popoverCard.RenderTransform = popTxGroup;

            _popoverContentGrid = new Grid();
            _popoverPillTranslate = new TranslateTransform(0.0, 0.0);
            _popoverHoverPill = new Border();
            _popoverHoverPill.CornerRadius = new CornerRadius(9);
            _popoverHoverPill.Background = BrushFromHex("#272C36");
            _popoverHoverPill.BorderBrush = BrushFromHex("#353C48");
            _popoverHoverPill.BorderThickness = new Thickness(1);
            _popoverHoverPill.HorizontalAlignment = WpfHorizontalAlignment.Stretch;
            _popoverHoverPill.VerticalAlignment = VerticalAlignment.Top;
            _popoverHoverPill.Height = 30;
            _popoverHoverPill.Opacity = 0.0;
            _popoverHoverPill.IsHitTestVisible = false;
            _popoverHoverPill.RenderTransform = _popoverPillTranslate;

            _popoverItemsHost = new StackPanel();
            _popoverItemsHost.MouseLeave += delegate
            {
                _popoverHoverPillVisible = false;
                HookMapRendering(true);
            };

            _popoverContentGrid.Children.Add(_popoverHoverPill);
            _popoverContentGrid.Children.Add(_popoverItemsHost);
            _popoverScroll = new ScrollViewer();
            _popoverScroll.VerticalScrollBarVisibility = ScrollBarVisibility.Auto;
            _popoverScroll.HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled;
            ApplyMatteScrollBarStyle(_popoverScroll);
            _popoverScroll.Content = _popoverContentGrid;
            _popoverCard.Child = _popoverScroll;
            _popoverCanvas.Children.Add(_popoverCard);
            _popoverLayer.Children.Add(_popoverCanvas);
            rootGrid.Children.Add(_popoverLayer);

            this.PreviewKeyDown += delegate(object s, System.Windows.Input.KeyEventArgs ke)
            {
                if (ke.Key == Key.Escape && _popoverVisible)
                {
                    ke.Handled = true;
                    ClosePopover(true);
                }
            };

            _rootCard.Child = rootGrid;
            outerMargin.Child = _rootCard;
            this.Content = outerMargin;
        }

        private WpfButton CreateTabButton(TextBlock label, int tabIdx)
        {
            WpfButton btn = new WpfButton();
            btn.Template = _tabBtnTemplate;
            btn.Content = label;
            btn.BorderThickness = new Thickness(0);
            btn.Padding = new Thickness(6, 9, 6, 8);
            btn.Cursor = System.Windows.Input.Cursors.Hand;
            int capturedIdx = tabIdx;
            btn.Click += delegate { SelectTab(capturedIdx); };
            return btn;
        }

        private static void ResetTabPanelTransform(UIElement panel, TranslateTransform tx, ScaleTransform sc)
        {
            if (panel != null)
            {
                panel.BeginAnimation(UIElement.OpacityProperty, null);
                panel.Opacity = 1.0;
                panel.IsHitTestVisible = true;
            }
            if (tx != null)
            {
                tx.BeginAnimation(TranslateTransform.XProperty, null);
                tx.X = 0.0;
            }
            if (sc != null)
            {
                sc.BeginAnimation(ScaleTransform.ScaleXProperty, null);
                sc.BeginAnimation(ScaleTransform.ScaleYProperty, null);
                sc.ScaleX = 1.0;
                sc.ScaleY = 1.0;
            }
        }

        private void SelectTab(int idx)
        {
            if (idx < 0 || idx > 2) idx = 0;
            int prevIdx = _activeTabIndex;
            _activeTabIndex = idx;
            int token = ++_tabAnimToken;

            bool canAnim = (prevIdx != idx) && IsWindowActivelyShown();
            if (canAnim)
            {
                _uiAnimLastStamp = Stopwatch.GetTimestamp();
                _tabTextBlendStartStamp = _uiAnimLastStamp;
                _tabTextBlendActive = true;
                if (_tabHomeText != null) _tabHomeText.FontWeight = (idx == 0) ? FontWeights.SemiBold : FontWeights.Medium;
                if (_tabAppsText != null) _tabAppsText.FontWeight = (idx == 1) ? FontWeights.SemiBold : FontWeights.Medium;
                if (_tabSettingsText != null) _tabSettingsText.FontWeight = (idx == 2) ? FontWeights.SemiBold : FontWeights.Medium;
            }
            else
            {
                _tabTextBlendActive = false;
                StyleTabText(_tabHomeText, _tabHomeTextBrush, idx == 0, false);
                StyleTabText(_tabAppsText, _tabAppsTextBrush, idx == 1, false);
                StyleTabText(_tabSettingsText, _tabSettingsTextBrush, idx == 2, false);
            }

            UpdateTabIndicator(idx, canAnim);

            UIElement[] panels = new UIElement[] { _tabHomePanel, _tabAppsPanel, _tabSettingsPanel };
            TranslateTransform[] txList = new TranslateTransform[] { _tabHomeTranslate, _tabAppsTranslate, _tabSettingsTranslate };
            ScaleTransform[] scList = new ScaleTransform[] { _tabHomeScale, _tabAppsScale, _tabSettingsScale };

            if (canAnim)
            {
                int prevOut = _tabSlideActive ? _tabSlideToIdx : prevIdx;
                for (int k = 0; k < 3; k++)
                {
                    if (k == idx || k == prevOut) continue;
                    ClearPanelGpuCache(panels[k]);
                    ResetTabPanelTransform(panels[k], txList[k], scList[k]);
                    if (panels[k] != null) panels[k].Visibility = Visibility.Collapsed;
                }

                if (prevOut >= 0 && prevOut <= 2 && prevOut != idx && panels[prevOut] != null)
                {
                    Panel.SetZIndex(panels[prevOut], 1);
                    panels[prevOut].Visibility = Visibility.Visible;
                    panels[prevOut].IsHitTestVisible = false;
                    EnsurePanelGpuCache(panels[prevOut]);
                }

                if (panels[idx] != null)
                {
                    Panel.SetZIndex(panels[idx], 2);
                    panels[idx].Visibility = Visibility.Visible;
                    panels[idx].IsHitTestVisible = true;
                    EnsurePanelGpuCache(panels[idx]);
                    panels[idx].Opacity = 0.0;
                    double dir = (idx > prevIdx) ? 1.0 : -1.0;
                    if (txList[idx] != null) txList[idx].X = 52.0 * dir;
                    if (scList[idx] != null) { scList[idx].ScaleX = 0.986; scList[idx].ScaleY = 0.986; }
                }

                _tabSlideFromIdx = prevOut;
                _tabSlideToIdx = idx;
                _tabSlideDir = (idx > prevIdx) ? 1.0 : -1.0;
                _tabSlideStartStamp = Stopwatch.GetTimestamp();
                _tabSlideActive = true;
                HookMapRendering(true);
            }
            else
            {
                _tabSlideActive = false;
                for (int k = 0; k < 3; k++)
                {
                    ClearPanelGpuCache(panels[k]);
                    ResetTabPanelTransform(panels[k], txList[k], scList[k]);
                    if (panels[k] != null)
                    {
                        panels[k].Visibility = (k == idx) ? Visibility.Visible : Visibility.Collapsed;
                        if (k == idx) Panel.SetZIndex(panels[k], 2);
                    }
                }
            }
        }

        private void UpdateTabIndicator(int idx, bool animate)
        {
            if (_tabIndicatorTranslate == null || _tabGrid == null) return;
            double colW = (_tabGrid.ActualWidth > 20.0) ? (_tabGrid.ActualWidth / 3.0) : 122.0;
            _tabColWidth = colW;
            if (_tabPillHost != null && Math.Abs(_tabPillHost.Width - colW) > 0.5)
            {
                _tabPillHost.Width = colW;
            }
            double targetX = idx * colW;
            _tabPillTargetX = targetX;

            if (animate && IsWindowActivelyShown())
            {
                _uiAnimLastStamp = Stopwatch.GetTimestamp();
                _tabPillSpringActive = true;
                HookMapRendering(true);
            }
            else
            {
                _tabPillSpringActive = false;
                _tabPillX = targetX;
                _tabPillVel = 0.0;
                _tabIndicatorTranslate.X = targetX;
                if (_tabIndicatorScale != null) _tabIndicatorScale.ScaleX = 1.0;
            }
        }

        private static void StyleTabText(TextBlock text, SolidColorBrush brush, bool active, bool animate)
        {
            if (text == null) return;
            string hex = active ? "#DEDAD2" : "#6E7278";
            if (brush != null)
            {
                if (animate) AnimateBrushColor(brush, hex, 220);
                else SetBrushColorImmediate(brush, hex);
            }
            else
            {
                text.Foreground = BrushFromHex(hex);
            }
            text.FontWeight = active ? FontWeights.SemiBold : FontWeights.Medium;
        }

        private static void AnimateBrushColor(SolidColorBrush brush, string toHex, int ms)
        {
            if (brush == null) return;
            WpfColor target = ColorFromHex(toHex);
            ColorAnimation anim = new ColorAnimation(target, new Duration(TimeSpan.FromMilliseconds(ms)));
            anim.EasingFunction = CreateCubicEase();
            brush.BeginAnimation(SolidColorBrush.ColorProperty, anim);
        }

        private static RadialGradientBrush CreateSoftGlowBrush(string hex)
        {
            WpfColor c = ColorFromHex(hex);
            RadialGradientBrush rg = new RadialGradientBrush();
            rg.GradientStops.Add(new GradientStop(WpfColor.FromArgb(148, c.R, c.G, c.B), 0.0));
            rg.GradientStops.Add(new GradientStop(WpfColor.FromArgb(52, c.R, c.G, c.B), 0.50));
            rg.GradientStops.Add(new GradientStop(WpfColor.FromArgb(0, c.R, c.G, c.B), 1.0));
            rg.Freeze();
            return rg;
        }

        private static void SetBrushColorImmediate(SolidColorBrush brush, string hex)
        {
            if (brush == null) return;
            brush.BeginAnimation(SolidColorBrush.ColorProperty, null);
            brush.Color = ColorFromHex(hex);
        }

        private void SetHeroVisualTheme(string mode, string powerTip, string shieldHex, string iconStrokeHex,
            string dotHex, string ringBgHex, string ringBdHex)
        {
            string prevMode = _mapVisualMode;
            _mapVisualMode = (mode == "transition_on" || mode == "transition_off") ? "transition" : mode;
            if (_powerButton != null) _powerButton.ToolTip = powerTip;
            WpfBrush activeMeshBrush = BrushFromHex(shieldHex);
            WpfBrush topMeshBrush = BrushFromHex(iconStrokeHex);
            if (_titleMeshActiveSpoke != null) _titleMeshActiveSpoke.Stroke = activeMeshBrush;
            if (_titleMeshCenterNode != null) _titleMeshCenterNode.Fill = activeMeshBrush;
            if (_titleMeshTopNode != null) _titleMeshTopNode.Fill = topMeshBrush;

            bool animate = IsWindowActivelyShown();
            if (animate)
            {
                AnimateBrushColor(_heroStatusDotBrush, dotHex, 240);
                AnimateBrushColor(_powerRingBgBrush, ringBgHex, 240);
                AnimateBrushColor(_powerRingBorderBrush, ringBdHex, 240);
                AnimateBrushColor(_powerIconBrush, iconStrokeHex, 240);
            }
            else
            {
                SetBrushColorImmediate(_heroStatusDotBrush, dotHex);
                SetBrushColorImmediate(_powerRingBgBrush, ringBgHex);
                SetBrushColorImmediate(_powerRingBorderBrush, ringBdHex);
                SetBrushColorImmediate(_powerIconBrush, iconStrokeHex);
            }

            bool showRoute = (mode == "on" || mode == "starting" || mode == "transition_on");
            bool triggerLockRipple = (mode == "on" && (prevMode == "transition" || prevMode == "starting"));

            if (mode == "on")
            {
                _mapConnectingPulseActive = false;
                StartArcColorTransition("#7C9E89", animate);
                SetPowerOrbitActive(false, "", animate);
                if (animate && (prevMode == "transition" || prevMode == "starting"))
                {
                    TriggerPowerPulse("#7C9E89", true);
                }
            }
            else if (mode == "transition_on" || mode == "starting")
            {
                if (!_mapConnectingPulseActive)
                {
                    _mapPulseStartStamp = Stopwatch.GetTimestamp();
                }
                _mapConnectingPulseActive = animate && IsWindowActivelyShown();
                StartArcColorTransition("#C2A679", animate);
                SetPowerOrbitActive(true, "#C2A679", animate);
            }
            else if (mode == "transition_off")
            {
                _mapConnectingPulseActive = false;
                StartArcColorTransition("#78808A", animate);
                SetPowerOrbitActive(false, "", animate);
                if (animate)
                {
                    TriggerPowerPulse("#8E9299", false);
                }
            }
            else
            {
                _mapConnectingPulseActive = false;
                StartArcColorTransition("#686E78", animate);
                SetPowerOrbitActive(false, "", animate);
                if (animate && (prevMode == "transition" || prevMode == "on"))
                {
                    TriggerPowerPulse("#8E9299", false);
                }
            }

            StartMapCameraTransition(showRoute, animate, triggerLockRipple);
        }

        private void SetHeroDotPulse(bool active)
        {
            if (_heroStatusDot == null) return;
            if (active && _actionInFlight && IsWindowActivelyShown())
            {
                DoubleAnimation pulse = new DoubleAnimation(1.0, 0.35, new Duration(TimeSpan.FromMilliseconds(650)));
                pulse.AutoReverse = true;
                pulse.RepeatBehavior = RepeatBehavior.Forever;
                Timeline.SetDesiredFrameRate(pulse, 30);
                _heroStatusDot.BeginAnimation(UIElement.OpacityProperty, pulse);
            }
            else
            {
                _heroStatusDot.BeginAnimation(UIElement.OpacityProperty, null);
                _heroStatusDot.Opacity = 1.0;
            }
        }

        private Grid CreateFlatTelemetryCell(string label, out TextBlock valueText)
        {
            Grid cell = new Grid();
            cell.Margin = new Thickness(4, 0, 4, 0);

            StackPanel sp = new StackPanel();
            sp.HorizontalAlignment = WpfHorizontalAlignment.Center;
            sp.VerticalAlignment = VerticalAlignment.Center;

            TextBlock lbl = new TextBlock();
            lbl.Text = label;
            lbl.Foreground = BrushFromHex("#6E7278");
            lbl.FontSize = 8.8;
            lbl.FontWeight = FontWeights.SemiBold;
            lbl.HorizontalAlignment = WpfHorizontalAlignment.Center;

            valueText = new TextBlock();
            valueText.Text = "\u2014";
            valueText.Foreground = BrushFromHex("#DEDAD2");
            valueText.FontSize = 12.6;
            valueText.FontWeight = FontWeights.SemiBold;
            valueText.HorizontalAlignment = WpfHorizontalAlignment.Center;
            valueText.Margin = new Thickness(0, 2, 0, 0);

            sp.Children.Add(lbl);
            sp.Children.Add(valueText);
            cell.Children.Add(sp);
            return cell;
        }

        private WpfCheckBox CreateSettingSwitchRow(StackPanel parent, string title, string sub, ControlTemplate swTemplate, bool dividerAbove)
        {
            if (dividerAbove)
            {
                Border div = new Border();
                div.Height = 1;
                div.Background = BrushFromHex("#282B30");
                parent.Children.Add(div);
            }

            Grid g = new Grid();
            g.Margin = new Thickness(0, 6, 0, 6);
            g.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            g.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

            StackPanel textCol = new StackPanel();
            textCol.VerticalAlignment = VerticalAlignment.Center;
            textCol.Margin = new Thickness(0, 0, 10, 0);

            TextBlock t1 = new TextBlock();
            t1.Text = title;
            t1.Foreground = BrushFromHex("#DEDAD2");
            t1.FontSize = 11.8;
            t1.FontWeight = FontWeights.Medium;

            TextBlock t2 = new TextBlock();
            t2.Text = sub;
            t2.Foreground = BrushFromHex("#8E9299");
            t2.FontSize = 10.1;
            t2.Margin = new Thickness(0, 1, 0, 0);

            textCol.Children.Add(t1);
            textCol.Children.Add(t2);
            Grid.SetColumn(textCol, 0);

            WpfCheckBox cb = new WpfCheckBox();
            cb.Template = swTemplate;
            cb.VerticalAlignment = VerticalAlignment.Center;
            Grid.SetColumn(cb, 1);

            g.Children.Add(textCol);
            g.Children.Add(cb);
            parent.Children.Add(g);
            return cb;
        }

        private static string FormatPreferredProfileShort(string pref, DaemonStatus st)
        {
            if (pref == "xhttp-443") return "XHTTP :443 \u25BE";
            if (pref == "hy2-udp") return "Hysteria2 UDP \u25BE";
            if (pref == "vision-443") return "Vision :443 \u25BE";
            if (pref == "xhttp-8443") return "XHTTP :8443 \u25BE";
            if (pref == "ws-80") return "WS :80 \u25BE";
            if (pref == "mobile-2083") return "Mobile :2083 \u25BE";
            if (!string.IsNullOrEmpty(pref) && pref.StartsWith("sub_auto_"))
            {
                return "Подписка \u25BE";
            }
            if (!string.IsNullOrEmpty(pref) && pref.StartsWith("sub_"))
            {
                string lbl = (st != null && !string.IsNullOrEmpty(st.ActiveProfileLabel)) ? st.ActiveProfileLabel.Trim() : "Сервер";
                if (lbl.Length > 15) lbl = lbl.Substring(0, 14) + "\u2026";
                return lbl + " \u25BE";
            }
            return "Авто \u25BE";
        }

        private void ClosePopover(bool animate)
        {
            if (!_popoverVisible || _popoverLayer == null) return;
            if (!animate || !IsWindowActivelyShown())
            {
                _popoverAnimActive = false;
                _popoverHoverPillSpringActive = false;
                _popoverHoverPillVisible = false;
                _popoverPillOpacity = 0.0;
                _popoverVisible = false;
                ClearPanelGpuCache(_popoverCard);
                _popoverLayer.Visibility = Visibility.Collapsed;
                if (_popoverItemsHost != null) _popoverItemsHost.Children.Clear();
                return;
            }
            if (_popoverAnimActive && !_popoverAnimatingOpen) return;
            EnsurePanelGpuCache(_popoverCard);
            _popoverAnimatingOpen = false;
            _popoverAnimStartStamp = Stopwatch.GetTimestamp();
            _popoverAnimActive = true;
            _popoverHoverPillVisible = false;
            HookMapRendering(true);
        }

        private Border CreatePopoverMenuRow(string leftMark, string text, string rightTag, string titleHex, bool isSelected, Action onClick)
        {
            Border row = new Border();
            row.Background = WpfBrushes.Transparent;
            row.CornerRadius = new CornerRadius(9);
            row.Padding = new Thickness(9, 7, 10, 7);
            row.Margin = new Thickness(0, 1, 0, 1);
            row.Cursor = System.Windows.Input.Cursors.Hand;

            Grid g = new Grid();
            g.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(16) });
            g.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            g.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

            TextBlock markTb = new TextBlock();
            markTb.Text = leftMark;
            markTb.Foreground = BrushFromHex(isSelected ? "#A8C4B2" : "#7C9E89");
            markTb.FontSize = 11.4;
            markTb.FontWeight = FontWeights.SemiBold;
            markTb.VerticalAlignment = VerticalAlignment.Center;
            Grid.SetColumn(markTb, 0);

            TextBlock titleTb = new TextBlock();
            titleTb.Text = text;
            titleTb.Foreground = BrushFromHex(titleHex);
            titleTb.FontSize = 11.7;
            titleTb.FontWeight = isSelected ? FontWeights.SemiBold : FontWeights.Normal;
            titleTb.VerticalAlignment = VerticalAlignment.Center;
            titleTb.TextTrimming = TextTrimming.CharacterEllipsis;
            Grid.SetColumn(titleTb, 1);

            g.Children.Add(markTb);
            g.Children.Add(titleTb);

            if (!string.IsNullOrEmpty(rightTag))
            {
                Border pill = new Border();
                pill.Background = BrushFromHex("#22262D");
                pill.BorderBrush = BrushFromHex("#2E343D");
                pill.BorderThickness = new Thickness(1);
                pill.CornerRadius = new CornerRadius(6);
                pill.Padding = new Thickness(5.5, 1.5, 5.5, 1.5);
                pill.Margin = new Thickness(8, 0, 0, 0);
                pill.VerticalAlignment = VerticalAlignment.Center;

                TextBlock tagTb = new TextBlock();
                tagTb.Text = rightTag;
                tagTb.Foreground = BrushFromHex(rightTag.IndexOf('\u2605') >= 0 ? "#D8C3A0" : "#8E9299");
                tagTb.FontSize = 10.0;
                tagTb.FontWeight = FontWeights.Medium;
                pill.Child = tagTb;
                Grid.SetColumn(pill, 2);
                g.Children.Add(pill);
            }

            row.Child = g;

            row.MouseEnter += delegate
            {
                if (_popoverItemsHost == null || _popoverHoverPill == null) return;
                try
                {
                    System.Windows.Point pt = row.TranslatePoint(new System.Windows.Point(0, 0), _popoverItemsHost);
                    double rowH = (row.ActualHeight > 2.0) ? row.ActualHeight : 30.0;
                    double rowW = (_popoverItemsHost.ActualWidth > 10.0) ? _popoverItemsHost.ActualWidth : 238.0;
                    _popoverHoverPill.Width = rowW;
                    _popoverHoverPill.Height = rowH;
                    if (!_popoverHoverPillVisible)
                    {
                        _popoverPillY = pt.Y;
                        if (_popoverPillTranslate != null) _popoverPillTranslate.Y = pt.Y;
                    }
                    _popoverPillTargetY = pt.Y;
                    _popoverHoverPillVisible = true;
                    _popoverHoverPillSpringActive = true;
                    _uiAnimLastStamp = Stopwatch.GetTimestamp();
                    HookMapRendering(true);
                }
                catch { }
            };

            row.MouseLeftButtonDown += delegate(object s, MouseButtonEventArgs e)
            {
                e.Handled = true;
                ClosePopover(true);
                if (onClick != null) onClick();
            };

            return row;
        }

        private void ShowInWindowPopover(UIElement anchor, bool opensUpward)
        {
            if (_popoverLayer == null || _popoverCard == null || _popoverItemsHost == null || _rootGrid == null) return;

            _popoverHoverPillVisible = false;
            _popoverHoverPillSpringActive = false;
            _popoverPillOpacity = 0.0;
            if (_popoverHoverPill != null) _popoverHoverPill.Opacity = 0.0;

            double hostW = (_rootGrid.ActualWidth > 100.0) ? _rootGrid.ActualWidth : 388.0;
            double hostH = (_rootGrid.ActualHeight > 100.0) ? _rootGrid.ActualHeight : 594.0;
            if (_popoverScroll != null)
            {
                _popoverScroll.ScrollToVerticalOffset(0.0);
            }
            double maxPopH = Math.Max(160.0, hostH - 92.0);
            _popoverCard.MaxHeight = maxPopH;
            _popoverCard.Measure(new System.Windows.Size(hostW - 28.0, maxPopH));
            double popW = _popoverCard.DesiredSize.Width;
            double popH = Math.Min(maxPopH, _popoverCard.DesiredSize.Height);

            double ax = hostW * 0.5;
            double ay = hostH * 0.5;
            double ah = 30.0;
            if (anchor != null)
            {
                try
                {
                    System.Windows.Point ap = anchor.TranslatePoint(new System.Windows.Point(0, 0), _rootGrid);
                    ax = ap.X;
                    ay = ap.Y;
                    FrameworkElement fe = anchor as FrameworkElement;
                    if (fe != null && fe.ActualHeight > 1.0) ah = fe.ActualHeight;
                }
                catch { }
            }

            double left = Math.Max(14.0, Math.Min(hostW - popW - 14.0, ax));
            double top = opensUpward
                ? Math.Max(36.0, Math.Min(hostH - popH - 14.0, ay - popH - 6.0))
                : Math.Max(36.0, Math.Min(hostH - popH - 50.0, ay + ah + 6.0));

            Canvas.SetLeft(_popoverCard, left);
            Canvas.SetTop(_popoverCard, top);
            _popoverCard.RenderTransformOrigin = new System.Windows.Point(0.5, opensUpward ? 1.0 : 0.0);

            _popoverOpensUpward = opensUpward;
            _popoverVisible = true;
            _popoverLayer.Visibility = Visibility.Visible;

            if (IsWindowActivelyShown())
            {
                EnsurePanelGpuCache(_popoverCard);
                if (_popoverBackdrop != null) _popoverBackdrop.Opacity = 0.0;
                _popoverCard.Opacity = 0.0;
                if (_popoverScale != null) { _popoverScale.ScaleX = 0.93; _popoverScale.ScaleY = 0.93; }
                if (_popoverTranslate != null) _popoverTranslate.Y = opensUpward ? 12.0 : -12.0;

                _uiAnimLastStamp = Stopwatch.GetTimestamp();
                _popoverAnimStartStamp = _uiAnimLastStamp;
                _popoverAnimatingOpen = true;
                _popoverAnimActive = true;
                HookMapRendering(true);
            }
            else
            {
                ClearPanelGpuCache(_popoverCard);
                if (_popoverBackdrop != null) _popoverBackdrop.Opacity = 1.0;
                _popoverCard.Opacity = 1.0;
                if (_popoverScale != null) { _popoverScale.ScaleX = 1.0; _popoverScale.ScaleY = 1.0; }
                if (_popoverTranslate != null) _popoverTranslate.Y = 0.0;
            }
        }

        private void ProfileBtn_Click(object sender, RoutedEventArgs e)
        {
            if (_actionInFlight || _lastStatus == null || !_lastStatus.Online) return;
            UIElement anchor = (sender as UIElement) ?? _homeChannelBtn;
            OpenChannelPopover(anchor);
        }

        private void OpenChannelPopover(UIElement anchor)
        {
            if (_popoverItemsHost == null) return;
            if (_popoverVisible)
            {
                ClosePopover(false);
            }
            _popoverItemsHost.Children.Clear();
            bool opensUpward = (anchor != _homeChannelBtn);

            string curPref = string.IsNullOrEmpty(_lastStatus.PreferredProfile) ? "auto" : _lastStatus.PreferredProfile;
            string[,] opts = new string[,]
            {
                { "auto",        "Авто (приоритет :443 / UDP)" },
                { "xhttp-443",   "Только XHTTP :443 (TLS)" },
                { "hy2-udp",     "Только Hysteria2 (UDP)" },
                { "vision-443",  "Только Vision :443 (Reality)" },
                { "xhttp-8443",  "Только XHTTP :8443 (Резерв)" },
                { "ws-80",       "Только WS :80 (HTTP Резерв)" },
                { "mobile-2083", "Только Mobile :2083 (Обход БС)" }
            };
            string bestPingId = "";
            int bestPingVal = int.MaxValue;
            foreach (KeyValuePair<string, int> kv in _profilePings)
            {
                if (kv.Value > 0 && kv.Value < bestPingVal)
                {
                    bestPingVal = kv.Value;
                    bestPingId = kv.Key;
                }
            }
            for (int i = 0; i < opts.GetLength(0); i++)
            {
                string profId = opts[i, 0];
                string profTitle = opts[i, 1];
                bool isSel = (curPref == profId);
                bool isFastest = (!string.IsNullOrEmpty(bestPingId) && profId == bestPingId);
                string pingTag = "";
                int pingMs;
                if (profId != "auto" && _profilePings.TryGetValue(profId, out pingMs))
                {
                    pingTag = (pingMs > 0) ? (pingMs + " мс" + (isFastest ? " \u2605" : "")) : "таймаут";
                }
                string hex = isSel ? "#A8C4B2" : (isFastest ? "#D8C3A0" : "#DEDAD2");
                string capturedId = profId;
                _popoverItemsHost.Children.Add(CreatePopoverMenuRow(
                    isSel ? "\u2713" : "",
                    profTitle,
                    pingTag,
                    hex,
                    isSel || isFastest,
                    delegate
                    {
                        string payload = "{\"profile\":\"" + EscapeJson(capturedId) + "\"}";
                        string actTitle = (capturedId == "auto") ? "Перегонка каналов..." : "Смена канала...";
                        string actMsg = (capturedId == "auto") ? "Подбираем самый быстрый канал (36 КБ гонка)..." : "Применяем выбранный канал подключения...";
                        RunActionPost("/config/profile", payload, actTitle, actMsg);
                    }));
            }

            Border sep = new Border();
            sep.Height = 1;
            sep.Background = BrushFromHex("#282D34");
            sep.Margin = new Thickness(6, 4, 6, 4);
            _popoverItemsHost.Children.Add(sep);

            Border probeRow = CreatePopoverMenuRow(
                "\u27F3",
                _probingProfiles ? "Проверка всех каналов..." : "Проверить все каналы",
                "36 КБ",
                _probingProfiles ? "#5E626A" : "#A8C4B2",
                false,
                delegate
                {
                    if (!_probingProfiles)
                    {
                        RunProfilesProbeAsync(true, anchor);
                    }
                });
            probeRow.IsEnabled = !_probingProfiles;
            _popoverItemsHost.Children.Add(probeRow);

            if (_cachedSubs != null && _cachedSubs.Count > 0)
            {
                Border sepSubs = new Border();
                sepSubs.Height = 1;
                sepSubs.Background = BrushFromHex("#282D34");
                sepSubs.Margin = new Thickness(6, 4, 6, 4);
                _popoverItemsHost.Children.Add(sepSubs);

                foreach (SubscriptionItem sItem in _cachedSubs)
                {
                    if (sItem == null || sItem.Nodes.Count == 0) continue;
                    string autoSubId = "sub_auto_" + sItem.Id;
                    bool isSubSel = (curPref == autoSubId);
                    string subTitle = sItem.Name;
                    if (subTitle.Length > 18) subTitle = subTitle.Substring(0, 17) + "\u2026";
                    string capAutoId = autoSubId;
                    string capName = sItem.Name;
                    _popoverItemsHost.Children.Add(CreatePopoverMenuRow(
                        isSubSel ? "\u2713" : "\u2605",
                        "Подписка: " + subTitle,
                        "Авто \u2022 " + sItem.Nodes.Count,
                        isSubSel ? "#A8C4B2" : "#DEDAD2",
                        isSubSel,
                        delegate
                        {
                            string payload = "{\"profile\":\"" + EscapeJson(capAutoId) + "\"}";
                            RunActionPost("/config/profile", payload, "Подписка...", "Умный автоподбор лучшего сервера из «" + capName + "»...");
                        }));

                    if (curPref.StartsWith("sub_" + sItem.Id + "_", StringComparison.Ordinal))
                    {
                        string manualName = !string.IsNullOrEmpty(_lastStatus.ActiveProfileLabel) ? _lastStatus.ActiveProfileLabel : "Выбранный сервер";
                        if (manualName.Length > 22) manualName = manualName.Substring(0, 21) + "\u2026";
                        _popoverItemsHost.Children.Add(CreatePopoverMenuRow(
                            "\u2713",
                            "  " + manualName,
                            "Вручную",
                            "#A8C4B2",
                            true,
                            delegate
                            {
                                SubsBtn_Click(this, new RoutedEventArgs());
                            }));
                    }
                }
            }

            Border sepSubsManage = new Border();
            sepSubsManage.Height = 1;
            sepSubsManage.Background = BrushFromHex("#282D34");
            sepSubsManage.Margin = new Thickness(6, 4, 6, 4);
            _popoverItemsHost.Children.Add(sepSubsManage);

            _popoverItemsHost.Children.Add(CreatePopoverMenuRow(
                "\u2699",
                "Подписки и серверы...",
                (_lastStatus.SubscriptionsCount > 0) ? (_lastStatus.SubscriptionsCount + " подп.") : "+",
                "#DEDAD2",
                false,
                delegate
                {
                    SubsBtn_Click(this, new RoutedEventArgs());
                }));

            ShowInWindowPopover(anchor, opensUpward);
        }

        private void RefreshCachedSubscriptionsAsync()
        {
            if (_subsRefreshInFlight || _allowClose) return;
            _subsRefreshInFlight = true;
            Task.Factory.StartNew(delegate()
            {
                return CallDaemonRawJson("GET", "/subscriptions", null, 5000);
            }).ContinueWith(delegate(Task<string> t)
            {
                string raw = (t.Exception == null) ? t.Result : "";
                List<SubscriptionItem> items = string.IsNullOrEmpty(raw) ? null : SubscriptionsDialog.ParseSubscriptionsListJson(raw);
                this.Dispatcher.BeginInvoke(new Action(delegate()
                {
                    _subsRefreshInFlight = false;
                    if (_allowClose || items == null) return;
                    _cachedSubs = items;
                }));
            });
        }

        private void SubsBtn_Click(object sender, RoutedEventArgs e)
        {
            if (_actionInFlight || _lastStatus == null || !_lastStatus.Online) return;
            string actId = _lastStatus.ActiveProfile ?? "";
            string prefId = _lastStatus.PreferredProfile ?? "auto";
            SubscriptionsDialog dlg = new SubscriptionsDialog(
                this,
                _flatBtnTemplate,
                actId,
                prefId,
                delegate(string m, string p, string b, int t)
                {
                    if (string.Equals(m, "POST", StringComparison.OrdinalIgnoreCase))
                    {
                        Interlocked.Increment(ref _statusEpoch);
                    }
                    return CallDaemonRawJson(m, p, b, t);
                },
                delegate { PollStatusAsync(); RefreshCachedSubscriptionsAsync(); });
            _modalDialogOpen = true;
            _queuedSwitchPending = false;
            dlg.ShowDialog();
            _modalDialogOpen = false;
            if (dlg.Subscriptions != null)
            {
                _cachedSubs = dlg.Subscriptions;
            }
            if (_queuedSwitchPending && _lastStatus != null && _lastStatus.VpnEnabled)
            {
                _queuedSwitchPending = false;
                StartDestSwitchTransition(_queuedDestLat, _queuedDestLon, _queuedDestCity);
            }
            else if (dlg.ProfileChanged && !_destGeoInFlight && _lastStatus != null && _lastStatus.VpnEnabled)
            {
                StartDestSwitchTransition(_destLat, _destLon, _destCity);
            }
            PollStatusAsync();
        }

        private void RunProfilesProbeAsync(bool reopenMenu, UIElement reopenAnchor)
        {
            if (_probingProfiles || _actionInFlight) return;
            _probingProfiles = true;
            _diagText.Text = "Проверяем все 6 каналов (36 КБ тест ~5 с)...";
            _diagText.Foreground = BrushFromHex("#C2A679");

            Task.Factory.StartNew(delegate()
            {
                Dictionary<string, int> map = new Dictionary<string, int>();
                try
                {
                    string raw = CallDaemonRawJson("POST", "/profiles/probe", "{}", 15000);
                    if (!string.IsNullOrEmpty(raw))
                    {
                        JavaScriptSerializer ser = new JavaScriptSerializer();
                        Dictionary<string, object> root = ser.Deserialize<Dictionary<string, object>>(raw);
                        object resObj;
                        if (root != null && root.TryGetValue("results", out resObj) && resObj is Dictionary<string, object>)
                        {
                            Dictionary<string, object> resDict = (Dictionary<string, object>)resObj;
                            foreach (KeyValuePair<string, object> kv in resDict)
                            {
                                try { map[kv.Key] = Convert.ToInt32(kv.Value); } catch { map[kv.Key] = -1; }
                            }
                        }
                    }
                }
                catch { }
                return map;
            }).ContinueWith(delegate(Task<Dictionary<string, int>> t)
            {
                this.Dispatcher.BeginInvoke(new Action(delegate()
                {
                    _probingProfiles = false;
                    if (_allowClose) return;
                    Dictionary<string, int> resMap = (t.Exception == null && t.Result != null) ? t.Result : new Dictionary<string, int>();
                    if (resMap.Count > 0)
                    {
                        _profilePings = resMap;
                        List<string> alive = new List<string>();
                        string[,] labels = new string[,]
                        {
                            { "hy2-udp",     "Hysteria2" },
                            { "xhttp-443",   "XHTTP :443" },
                            { "vision-443",  "Vision :443" },
                            { "xhttp-8443",  "XHTTP :8443" },
                            { "ws-80",       "WS :80" },
                            { "mobile-2083", "Mobile :2083" }
                        };
                        string fastId = "";
                        int fastMs = int.MaxValue;
                        for (int i = 0; i < labels.GetLength(0); i++)
                        {
                            int msCheck;
                            if (resMap.TryGetValue(labels[i, 0], out msCheck) && msCheck > 0 && msCheck < fastMs)
                            {
                                fastMs = msCheck;
                                fastId = labels[i, 0];
                            }
                        }
                        for (int i = 0; i < labels.GetLength(0); i++)
                        {
                            int ms;
                            if (resMap.TryGetValue(labels[i, 0], out ms) && ms > 0)
                            {
                                string star = (labels[i, 0] == fastId) ? "\u2605" : "";
                                alive.Add(labels[i, 1] + " " + ms + "мс" + star);
                            }
                        }
                        if (alive.Count > 0)
                        {
                            _diagText.Text = "Живые (" + alive.Count + "/6): " + string.Join(", ", alive.ToArray());
                            _diagText.Foreground = BrushFromHex("#A8C4B2");
                        }
                        else
                        {
                            _diagText.Text = "Ни один канал не ответил — проверьте сеть";
                            _diagText.Foreground = BrushFromHex("#D4A19C");
                        }
                        UIElement targetAnchor = (reopenAnchor != null && reopenAnchor.IsVisible) ? reopenAnchor : _homeChannelBtn;
                        if (reopenMenu && IsWindowActivelyShown() && targetAnchor != null && targetAnchor.IsEnabled)
                        {
                            ProfileBtn_Click(targetAnchor, null);
                        }
                    }
                    else
                    {
                        _diagText.Text = "Не удалось выполнить проверку каналов";
                        _diagText.Foreground = BrushFromHex("#D4A19C");
                    }
                }));
            });
        }

        private WpfButton CreateBottomButton(string text, ControlTemplate template)
        {
            WpfButton btn = new WpfButton();
            btn.Template = template;
            btn.Content = new TextBlock
            {
                Text = text,
                Foreground = BrushFromHex("#DEDAD2"),
                FontSize = 11.6,
                FontWeight = FontWeights.Medium
            };
            btn.Background = BrushFromHex("#202327");
            btn.BorderBrush = BrushFromHex("#2E333B");
            btn.BorderThickness = new Thickness(1);
            btn.Padding = new Thickness(8, 8, 8, 8);
            btn.Cursor = System.Windows.Input.Cursors.Hand;
            return btn;
        }

        private WpfButton CreateCompactBottomButton(string text, ControlTemplate template)
        {
            WpfButton btn = new WpfButton();
            btn.Template = template;
            btn.Content = new TextBlock
            {
                Text = text,
                Foreground = BrushFromHex("#DEDAD2"),
                FontSize = 11.1,
                FontWeight = FontWeights.Medium
            };
            btn.Background = BrushFromHex("#202327");
            btn.BorderBrush = BrushFromHex("#2E333B");
            btn.BorderThickness = new Thickness(1);
            btn.Padding = new Thickness(8, 6.5, 8, 6.5);
            btn.Cursor = System.Windows.Input.Cursors.Hand;
            return btn;
        }

        private void FlashButtonLabel(WpfButton btn, string tempText, string originalText)
        {
            TextBlock tb = btn.Content as TextBlock;
            if (tb == null) return;
            tb.Text = tempText;
            tb.Foreground = BrushFromHex("#A8C4B2");
            DispatcherTimer restore = new DispatcherTimer();
            restore.Interval = TimeSpan.FromMilliseconds(1800);
            restore.Tick += delegate
            {
                restore.Stop();
                if (!_allowClose)
                {
                    tb.Text = originalText;
                    tb.Foreground = BrushFromHex("#DEDAD2");
                }
            };
            restore.Start();
        }

        private void LeakCheckBtn_Click(object sender, RoutedEventArgs e)
        {
            if (_lastStatus == null || !_lastStatus.Online) return;
            LeakCheckDialog dlg = new LeakCheckDialog(this, _flatBtnTemplate, delegate(string m, string p, string b, int t) { return CallDaemonRawJson(m, p, b, t); });
            dlg.ShowDialog();
        }

        private void GeodataBtn_Click(object sender, RoutedEventArgs e)
        {
            if (_actionInFlight || _lastStatus == null || !_lastStatus.Online) return;
            Interlocked.Increment(ref _statusEpoch);
            _geodataBtn.IsEnabled = false;
            _diagText.Text = "Загружаем свежие базы РФ (geosite / geoip)...";
            _diagText.Foreground = BrushFromHex("#C2A679");

            Task.Factory.StartNew(delegate()
            {
                return CallDaemonRawJson("POST", "/geodata/update", "{}", 6000);
            }).ContinueWith(delegate(Task<string> t)
            {
                this.Dispatcher.BeginInvoke(new Action(delegate()
                {
                    if (_allowClose) return;
                    _geodataBtn.IsEnabled = (_lastStatus != null && _lastStatus.Online && !_lastStatus.Starting);
                    string raw = (t.Exception == null) ? t.Result : "";
                    if (string.IsNullOrEmpty(raw))
                    {
                        _diagText.Text = "Не удалось запустить обновление баз РФ";
                        _diagText.Foreground = BrushFromHex("#D4A19C");
                        return;
                    }
                    try
                    {
                        JavaScriptSerializer ser = new JavaScriptSerializer();
                        Dictionary<string, object> d = ser.Deserialize<Dictionary<string, object>>(raw);
                        string msg = (d != null && d.ContainsKey("message")) ? (Convert.ToString(d["message"]) ?? "Проверка запущена") : "Проверка запущена";
                        bool running = d != null && d.ContainsKey("running") && Convert.ToBoolean(d["running"]);
                        _diagText.Text = msg;
                        _diagText.Foreground = BrushFromHex(running ? "#A8C4B2" : "#C2A679");
                    }
                    catch { }
                }));
            });
        }

        private void DomainsBtn_Click(object sender, RoutedEventArgs e)
        {
            if (_actionInFlight || _lastStatus == null || !_lastStatus.Online) return;
            DomainRulesDialog dlg = new DomainRulesDialog(this, _lastStatus.CustomDirectDomains, _lastStatus.CustomProxyDomains, _flatBtnTemplate, delegate(string m, string p, string b, int t) { return CallDaemonRawJson(m, p, b, t); });
            if (dlg.ShowDialog() == true)
            {
                string body = BuildJsonObject(new string[,]
                {
                    { "direct", dlg.ResultDirectText ?? "" },
                    { "proxy", dlg.ResultProxyText ?? "" }
                });
                _actionInFlight = true;
                Interlocked.Increment(ref _statusEpoch);
                _domainsBtn.IsEnabled = false;
                _diagText.Text = "Применяем правила доменов...";
                _diagText.Foreground = BrushFromHex("#C2A679");

                Task.Factory.StartNew(delegate()
                {
                    return CallDaemonApi("POST", "/config/domains", body, 45000);
                }).ContinueWith(delegate(Task<DaemonStatus> t)
                {
                    this.Dispatcher.BeginInvoke(new Action(delegate()
                    {
                        _actionInFlight = false;
                        _domainsBtn.IsEnabled = (_lastStatus != null && _lastStatus.Online);
                        if (_allowClose) return;
                        DaemonStatus st = (t.Exception == null) ? t.Result : new DaemonStatus();
                        if (st.Online)
                        {
                            _diagText.Text = "Правила доменов применены без разрыва соединений";
                            _diagText.Foreground = BrushFromHex("#A8C4B2");
                            ApplyStatus(st);
                        }
                        else
                        {
                            _diagText.Text = "Не удалось применить правила доменов (служба не отвечает)";
                            _diagText.Foreground = BrushFromHex("#D4A19C");
                        }
                    }));
                });
            }
        }

        private string ComputeAppsSignature(DaemonStatus st)
        {
            StringBuilder sb = new StringBuilder();
            sb.Append(st.Online ? '1' : '0');
            sb.Append(st.VpnEnabled ? '1' : '0');
            sb.Append(st.TunUp ? '1' : '0');
            sb.Append(st.NrptActive ? '1' : '0');
            sb.Append('|');
            if (st.Apps != null)
            {
                foreach (AppEntry a in st.Apps)
                {
                    sb.Append(a.Id).Append(':').Append(a.Name).Append(':').Append(a.Mode).Append(':')
                      .Append(a.Port).Append(':').Append(a.HttpPort).Append(':')
                      .Append(a.Enabled ? '1' : '0').Append(':').Append(a.Builtin ? '1' : '0')
                      .Append(':').Append(a.Domains ?? "").Append(';');
                }
            }
            return sb.ToString();
        }

        private void RebuildAppsList(DaemonStatus st)
        {
            string sig = ComputeAppsSignature(st);
            if (sig == _lastAppsSig) return;
            _lastAppsSig = sig;

            _appsListStack.Children.Clear();

            if (!st.Online || st.Apps == null || st.Apps.Count == 0)
            {
                _appsCountText.Text = "0";
                if (_tabAppsText != null) _tabAppsText.Text = "Программы";
                TextBlock empty = new TextBlock();
                empty.Text = st.Online ? "Список программ пуст" : "Служба не запущена";
                empty.Foreground = BrushFromHex("#6E7278");
                empty.FontSize = 11.5;
                empty.Margin = new Thickness(2, 4, 2, 4);
                _appsListStack.Children.Add(empty);
                return;
            }

            int enabledCount = 0;
            for (int i = 0; i < st.Apps.Count; i++)
            {
                AppEntry app = st.Apps[i];
                if (app.Enabled) enabledCount++;

                if (i > 0)
                {
                    Border div = new Border();
                    div.Height = 1;
                    div.Background = BrushFromHex("#282B30");
                    _appsListStack.Children.Add(div);
                }

                Border rowWrap = new Border();
                rowWrap.CornerRadius = new CornerRadius(8);
                rowWrap.Padding = new Thickness(6, 5, 4, 5);
                rowWrap.Margin = new Thickness(0, 1, 0, 1);
                SolidColorBrush rowBgBrush = new SolidColorBrush(ColorFromHex("#001E2329"));
                rowWrap.Background = rowBgBrush;
                rowWrap.RenderTransform = new TranslateTransform(0.0, 0.0);
                rowWrap.MouseEnter += delegate { AnimateBrushColor(rowBgBrush, "#FF1E2329", 110); };
                rowWrap.MouseLeave += delegate { AnimateBrushColor(rowBgBrush, "#001E2329", 150); };

                Grid row = new Grid();
                row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
                row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
                row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

                // Status dot
                Ellipse dot = new Ellipse();
                dot.Width = 7.5;
                dot.Height = 7.5;
                dot.Margin = new Thickness(0, 0, 9, 0);
                dot.VerticalAlignment = VerticalAlignment.Center;
                if (!st.VpnEnabled || !app.Enabled)
                {
                    dot.Fill = BrushFromHex("#4A4E57");
                }
                else if (app.Mode == "discord_tun" || app.Mode == "serein_tun" || app.Mode == "telegram_tun")
                {
                    dot.Fill = (st.TunUp && st.NrptActive) ? BrushFromHex("#7C9E89") : BrushFromHex("#C2A679");
                }
                else
                {
                    dot.Fill = BrushFromHex("#7C9E89");
                }
                Grid.SetColumn(dot, 0);

                // Name + Subtitle
                StackPanel info = new StackPanel();
                info.VerticalAlignment = VerticalAlignment.Center;
                info.Margin = new Thickness(0, 0, 8, 0);

                TextBlock nm = new TextBlock();
                nm.Text = app.Name;
                nm.Foreground = app.Enabled ? BrushFromHex("#DEDAD2") : BrushFromHex("#6E7278");
                nm.FontSize = 12.2;
                nm.FontWeight = FontWeights.Medium;
                nm.TextTrimming = TextTrimming.CharacterEllipsis;

                TextBlock sub = new TextBlock();
                sub.Text = FormatAppSubtitle(app, st);
                sub.Foreground = BrushFromHex("#8E9299");
                sub.FontSize = 10.4;
                sub.TextTrimming = TextTrimming.CharacterEllipsis;

                info.Children.Add(nm);
                info.Children.Add(sub);
                Grid.SetColumn(info, 1);

                // Controls: optional Launch, Toggle, optional Delete
                StackPanel ctrls = new StackPanel();
                ctrls.Orientation = WpfOrientation.Horizontal;
                ctrls.VerticalAlignment = VerticalAlignment.Center;

                if (!app.Builtin && app.Mode != "chromium_policy" && app.Mode != "gecko")
                {
                    AppEntry capturedLaunch = app;
                    WpfButton runBtn = new WpfButton();
                    runBtn.Template = _iconBtnTemplate;
                    runBtn.Content = new TextBlock { Text = "\u25B6", Foreground = BrushFromHex("#A8C4B2"), FontSize = 10.5 };
                    runBtn.ToolTip = "Запустить через VPN (:" + app.Port + ")";
                    runBtn.Cursor = System.Windows.Input.Cursors.Hand;
                    runBtn.Margin = new Thickness(0, 0, 4, 0);
                    runBtn.Click += delegate { LaunchCustomApp(capturedLaunch); };
                    ctrls.Children.Add(runBtn);
                }

                AppEntry capturedDiag = app;
                WpfButton diagAppBtn = new WpfButton();
                diagAppBtn.Template = _iconBtnTemplate;
                diagAppBtn.Content = new TextBlock { Text = "?", Foreground = BrushFromHex("#8E9299"), FontSize = 11.5, FontWeight = FontWeights.SemiBold };
                diagAppBtn.ToolTip = "Проверить, идёт ли трафик программы через VPN";
                diagAppBtn.Cursor = System.Windows.Input.Cursors.Hand;
                diagAppBtn.Margin = new Thickness(0, 0, 4, 0);
                diagAppBtn.Click += delegate { DiagnoseApp(capturedDiag); };
                ctrls.Children.Add(diagAppBtn);

                AppEntry capturedToggle = app;
                WpfCheckBox sw = new WpfCheckBox();
                sw.Template = _switchTemplate;
                sw.IsChecked = app.Enabled;
                sw.VerticalAlignment = VerticalAlignment.Center;
                sw.ToolTip = app.Enabled ? "Отключить VPN для этой программы" : "Включить VPN для этой программы";
                sw.Click += delegate
                {
                    bool nextState = (sw.IsChecked == true);
                    ToggleAppVpn(capturedToggle, nextState);
                };
                ctrls.Children.Add(sw);

                if (!app.Builtin)
                {
                    AppEntry capturedRemove = app;
                    WpfButton delBtn = new WpfButton();
                    delBtn.Template = _iconBtnTemplate;
                    delBtn.Content = new TextBlock { Text = "\u2715", Foreground = BrushFromHex("#C98A84"), FontSize = 11 };
                    delBtn.ToolTip = "Удалить программу из списка";
                    delBtn.Cursor = System.Windows.Input.Cursors.Hand;
                    delBtn.Margin = new Thickness(4, 0, 0, 0);
                    delBtn.Click += delegate { RemoveCustomApp(capturedRemove); };
                    ctrls.Children.Add(delBtn);
                }

                Grid.SetColumn(ctrls, 2);

                row.Children.Add(dot);
                row.Children.Add(info);
                row.Children.Add(ctrls);
                rowWrap.Child = row;
                _appsListStack.Children.Add(rowWrap);
            }

            _appsCountText.Text = enabledCount + " вкл.";
            if (_tabAppsText != null)
            {
                _tabAppsText.Text = (enabledCount > 0) ? ("Программы (" + enabledCount + ")") : "Программы";
            }
        }

        private static string FormatAppSubtitle(AppEntry app, DaemonStatus st)
        {
            if (!app.Enabled)
            {
                return "Отключено • идёт напрямую";
            }
            if (app.Mode == "discord_tun")
            {
                if (!st.VpnEnabled) return "Mini-TUN (VPN выключен)";
                return (st.TunUp && st.NrptActive) ? "Mini-TUN активен • чат + голос UDP" : "Запуск Mini-TUN...";
            }
            if (app.Mode == "serein_tun")
            {
                if (!st.VpnEnabled) return "Mini-TUN (VPN выключен)";
                return (st.TunUp && st.NrptActive) ? "Mini-TUN + WebView2 \u2022 чат + голос UDP" : "Запуск Mini-TUN...";
            }
            if (app.Mode == "telegram_tun")
            {
                if (!st.VpnEnabled) return "Mini-TUN (VPN выключен)";
                return (st.TunUp && st.NrptActive) ? "Mini-TUN + Mini Apps \u2022 :10816" : "Запуск Mini-TUN...";
            }
            string domNote = string.IsNullOrWhiteSpace(app.Domains) ? "" : " + домены";
            if (app.Mode == "chromium_policy")
            {
                return "Авто-прокси браузера • :" + app.Port + domNote;
            }
            if (app.Mode == "gecko")
            {
                return "Авто-прокси браузера • :" + app.Port + domNote;
            }
            if (app.Mode == "chromium_lnk")
            {
                return "Авто-ярлык браузера • :" + app.Port + domNote;
            }
            if (app.Mode == "spotify")
            {
                return "Встроенный прокси • :" + app.Port;
            }
            if (app.Mode == "chromium")
            {
                return "Ярлыки + WebView2 \u2022 :" + app.Port + domNote;
            }
            return string.IsNullOrWhiteSpace(app.Domains)
                ? ("WebView2 + прокси \u2022 :" + app.Port)
                : ("Mini-TUN + WebView2 \u2022 :" + app.Port);
        }

        private void RescanBrowsersBtn_Click(object sender, RoutedEventArgs e)
        {
            if (_actionInFlight || _lastStatus == null || !_lastStatus.Online) return;
            _actionInFlight = true;
            Interlocked.Increment(ref _statusEpoch);
            _rescanBrowsersBtn.IsEnabled = false;
            _addAppBtn.IsEnabled = false;
            _diagText.Text = "Ищем и настраиваем установленные браузеры...";
            _diagText.Foreground = BrushFromHex("#C2A679");

            Task.Factory.StartNew(delegate()
            {
                return CallDaemonApi("POST", "/browsers/rescan", null, 45000);
            }).ContinueWith(delegate(Task<DaemonStatus> t)
            {
                this.Dispatcher.BeginInvoke(new Action(delegate()
                {
                    _actionInFlight = false;
                    _rescanBrowsersBtn.IsEnabled = true;
                    _addAppBtn.IsEnabled = true;
                    if (_allowClose) return;
                    DaemonStatus st = (t.Exception == null) ? t.Result : new DaemonStatus();
                    if (st.Online)
                    {
                        _diagText.Text = "Список программ и браузеров обновлён по установленным на ПК";
                        _diagText.Foreground = BrushFromHex("#A8C4B2");
                        ApplyStatus(st);
                    }
                    else
                    {
                        _diagText.Text = "Не удалось обновить список программ (служба не отвечает)";
                        _diagText.Foreground = BrushFromHex("#D4A19C");
                    }
                }));
            });
        }

        private void AddAppBtn_Click(object sender, RoutedEventArgs e)
        {
            if (_lastStatus == null || !_lastStatus.Online || _actionInFlight) return;

            AddAppDialog dlg = new AddAppDialog(this, _lastStatus.Apps, _flatBtnTemplate);
            if (dlg.ShowDialog() == true)
            {
                string reqName = dlg.ResultName;
                string reqExe = dlg.ResultExe;
                string reqMode = dlg.ResultMode;
                string reqDomains = dlg.ResultDomains;

                string body = BuildJsonObject(new string[,]
                {
                    { "name", reqName },
                    { "exe", reqExe },
                    { "mode", reqMode },
                    { "domains", reqDomains }
                });

                _actionInFlight = true;
                Interlocked.Increment(ref _statusEpoch);
                _rescanBrowsersBtn.IsEnabled = false;
                _addAppBtn.IsEnabled = false;
                _diagText.Text = "Добавляем " + reqName + "...";
                _diagText.Foreground = BrushFromHex("#C2A679");

                Task.Factory.StartNew(delegate()
                {
                    return CallDaemonApi("POST", "/apps/add", body, 45000);
                }).ContinueWith(delegate(Task<DaemonStatus> t)
                {
                    this.Dispatcher.BeginInvoke(new Action(delegate()
                    {
                        _actionInFlight = false;
                        _rescanBrowsersBtn.IsEnabled = true;
                        _addAppBtn.IsEnabled = true;
                        if (_allowClose) return;
                        DaemonStatus st = (t.Exception == null) ? t.Result : new DaemonStatus();
                        if (st.Online)
                        {
                            AppEntry added = FindAppByExe(st.Apps, reqExe);
                            if (added != null && (added.Mode == "chromium_policy" || added.Mode == "gecko") && added.Port > 0)
                            {
                                if (added.Mode == "gecko")
                                {
                                    TryConfigureGeckoUserJs(added.Exe, added.Port, true);
                                }
                                _diagText.Text = added.Name + " добавлен и настроен автоматически (:" + added.Port + ")";
                            }
                            else if (added != null)
                            {
                                _diagText.Text = added.Name + " добавлен и настроен автоматически (:" + added.Port + ")";
                            }
                            _diagText.Foreground = BrushFromHex("#A8C4B2");
                            ApplyStatus(st);
                        }
                        else
                        {
                            _diagText.Text = "Не удалось добавить программу (служба не отвечает)";
                            _diagText.Foreground = BrushFromHex("#D4A19C");
                        }
                    }));
                });
            }
        }

        private void ToggleAppVpn(AppEntry app, bool enable)
        {
            if (_actionInFlight || _lastStatus == null || !_lastStatus.Online)
            {
                _lastAppsSig = "";
                RebuildAppsList(_lastStatus ?? new DaemonStatus());
                return;
            }
            string body = "{\"id\":\"" + EscapeJson(app.Id) + "\",\"enabled\":" + (enable ? "true" : "false") + "}";
            _diagText.Text = (enable ? "Включаем VPN для " : "Отключаем VPN для ") + app.Name + "...";
            _diagText.Foreground = BrushFromHex("#C2A679");

            bool heavy = (app.Mode == "discord_tun" || app.Mode == "serein_tun" || app.Mode == "telegram_tun" ||
                          app.Id == "spotify" || app.Mode == "proxy_env" || app.Mode == "chromium" || !string.IsNullOrWhiteSpace(app.Domains));
            if (heavy)
            {
                RunActionPost("/apps/toggle", body,
                    enable ? "Включение " + app.Name + "..." : "Отключение " + app.Name + "...",
                    "Обновляем маршруты Mini-TUN и NRPT");
            }
            else
            {
                _actionInFlight = true;
                Interlocked.Increment(ref _statusEpoch);
                Task.Factory.StartNew(delegate()
                {
                    return CallDaemonApi("POST", "/apps/toggle", body, 45000);
                }).ContinueWith(delegate(Task<DaemonStatus> t)
                {
                    this.Dispatcher.BeginInvoke(new Action(delegate()
                    {
                        _actionInFlight = false;
                        if (_allowClose) return;
                        DaemonStatus st = (t.Exception == null) ? t.Result : new DaemonStatus();
                        if (st.Online)
                        {
                            _diagText.Text = app.Name + (enable ? ": трафик через VPN" : ": переведён напрямую");
                            _diagText.Foreground = BrushFromHex("#A8C4B2");
                        }
                        else
                        {
                            _diagText.Text = "Не удалось переключить " + app.Name + " (служба не отвечает)";
                            _diagText.Foreground = BrushFromHex("#D4A19C");
                            _lastAppsSig = "";
                        }
                        ApplyStatus(st);
                        if (!st.Online) RebuildAppsList(_lastStatus ?? new DaemonStatus());
                    }));
                });
            }
        }

        private void RemoveCustomApp(AppEntry app)
        {
            if (_actionInFlight || app.Builtin) return;
            string body = "{\"id\":\"" + EscapeJson(app.Id) + "\"}";
            _diagText.Text = "Удаляем " + app.Name + "...";
            _diagText.Foreground = BrushFromHex("#C2A679");

            if (app.Mode == "gecko")
            {
                TryConfigureGeckoUserJs(app.Exe, app.Port, false);
            }

            _actionInFlight = true;
            Interlocked.Increment(ref _statusEpoch);
            Task.Factory.StartNew(delegate()
            {
                return CallDaemonApi("POST", "/apps/remove", body, 45000);
            }).ContinueWith(delegate(Task<DaemonStatus> t)
            {
                this.Dispatcher.BeginInvoke(new Action(delegate()
                {
                    _actionInFlight = false;
                    if (_allowClose) return;
                    DaemonStatus st = (t.Exception == null) ? t.Result : new DaemonStatus();
                    if (st.Online)
                    {
                        _diagText.Text = app.Name + " удалён из списка VPN";
                        _diagText.Foreground = BrushFromHex("#8E9299");
                    }
                    else
                    {
                        _diagText.Text = "Не удалось удалить " + app.Name + " (служба не отвечает)";
                        _diagText.Foreground = BrushFromHex("#D4A19C");
                        _lastAppsSig = "";
                    }
                    ApplyStatus(st);
                    if (!st.Online) RebuildAppsList(_lastStatus ?? new DaemonStatus());
                }));
            });
        }

        private static bool IsJetBrainsIdeExe(string exePath)
        {
            if (string.IsNullOrEmpty(exePath)) return false;
            string leaf = System.IO.Path.GetFileName(exePath.Trim().Trim('"')).ToLowerInvariant();
            switch (leaf)
            {
                case "studio64.exe":
                case "studio.exe":
                case "idea64.exe":
                case "idea.exe":
                case "pycharm64.exe":
                case "pycharm.exe":
                case "webstorm64.exe":
                case "webstorm.exe":
                case "rider64.exe":
                case "rider.exe":
                case "clion64.exe":
                case "clion.exe":
                case "goland64.exe":
                case "goland.exe":
                case "phpstorm64.exe":
                case "phpstorm.exe":
                case "datagrip64.exe":
                case "datagrip.exe":
                case "rubymine64.exe":
                case "rubymine.exe":
                    return true;
                default:
                    return false;
            }
        }

        private static void LaunchAppProcess(string exePath, string mode, int port, int httpPort)
        {
            ProcessStartInfo psi = new ProcessStartInfo();
            psi.FileName = exePath;
            string wd = System.IO.Path.GetDirectoryName(exePath);
            if (!string.IsNullOrEmpty(wd) && Directory.Exists(wd))
            {
                psi.WorkingDirectory = wd;
            }

            if (mode == "proxy_env" && !IsJetBrainsIdeExe(exePath))
            {
                psi.UseShellExecute = false;
                if (port > 0)
                {
                    string sp = "socks5h://127.0.0.1:" + port;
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
                psi.EnvironmentVariables["NO_PROXY"] = "localhost,127.0.0.1,::1,[::1],192.168.0.0/16,10.0.0.0/8,172.16.0.0/12";
                psi.EnvironmentVariables["no_proxy"] = "localhost,127.0.0.1,::1,[::1],192.168.0.0/16,10.0.0.0/8,172.16.0.0/12";
            }
            else if ((mode == "chromium" || mode == "chromium_lnk") && port > 0)
            {
                psi.UseShellExecute = false;
                psi.Arguments = "--proxy-server=\"socks5://127.0.0.1:" + port + "\" --proxy-bypass-list=\"localhost;127.0.0.1;[::1];192.168.*;10.*;172.16.0.0/12;<local>\" --force-webrtc-ip-handling-policy=disable_non_proxied_udp";
            }
            else
            {
                psi.UseShellExecute = true;
            }

            try
            {
                using (Process p = Process.Start(psi)) { }
            }
            catch (System.ComponentModel.Win32Exception)
            {
                ProcessStartInfo fallback = new ProcessStartInfo();
                fallback.FileName = exePath;
                if (!string.IsNullOrEmpty(psi.Arguments)) fallback.Arguments = psi.Arguments;
                if (!string.IsNullOrEmpty(wd) && Directory.Exists(wd)) fallback.WorkingDirectory = wd;
                fallback.UseShellExecute = true;
                using (Process p = Process.Start(fallback)) { }
            }
        }

        private void LaunchCustomApp(AppEntry app)
        {
            if (string.IsNullOrEmpty(app.Exe)) return;
            try
            {
                if (!File.Exists(app.Exe))
                {
                    _diagText.Text = "Файл не найден: " + app.Exe;
                    _diagText.Foreground = BrushFromHex("#D4A19C");
                    return;
                }

                string procName = System.IO.Path.GetFileNameWithoutExtension(app.Exe);
                bool alreadyRunning = false;
                try
                {
                    Process[] existing = Process.GetProcessesByName(procName);
                    alreadyRunning = (existing.Length > 0);
                    foreach (Process ep in existing)
                    {
                        try { ep.Dispose(); } catch { }
                    }
                }
                catch { }

                LaunchAppProcess(app.Exe, app.Mode, app.Port, app.HttpPort);

                if ((app.Mode == "chromium" || app.Mode == "chromium_lnk") && alreadyRunning)
                {
                    _diagText.Text = "Совет: закройте все окна " + app.Name + " и нажмите \u25B6 снова, чтобы прокси применился";
                    _diagText.Foreground = BrushFromHex("#C2A679");
                }
                else
                {
                    _diagText.Text = "Запущено через VPN: " + app.Name + " (:" + app.Port + ")";
                    _diagText.Foreground = BrushFromHex("#A8C4B2");
                }
            }
            catch (Exception ex)
            {
                _diagText.Text = "Ошибка запуска: " + ex.Message;
                _diagText.Foreground = BrushFromHex("#D4A19C");
            }
        }

        private void DiagnoseApp(AppEntry app)
        {
            if (app == null || _lastStatus == null || !_lastStatus.Online || _diagDialogInFlight) return;
            _diagDialogInFlight = true;
            _diagText.Text = "Проверяем соединения " + app.Name + "...";
            _diagText.Foreground = BrushFromHex("#C2A679");

            string appId = app.Id;
            string appName = app.Name;
            Task.Factory.StartNew(delegate()
            {
                return CallAppDiagnose(appId);
            }).ContinueWith(delegate(Task<AppDiagResult> t)
            {
                this.Dispatcher.BeginInvoke(new Action(delegate()
                {
                    if (_allowClose || !IsWindowActivelyShown())
                    {
                        _diagDialogInFlight = false;
                        return;
                    }
                    AppDiagResult res = (t.Exception == null && t.Result != null) ? t.Result : new AppDiagResult();
                    if (!res.Ok)
                    {
                        _diagDialogInFlight = false;
                        _diagText.Text = "Не удалось проверить трафик " + appName + " (служба не отвечает)";
                        _diagText.Foreground = BrushFromHex("#D4A19C");
                        return;
                    }
                    _diagText.Text = appName + ": " + res.Summary;
                    if (res.Status == "ok") _diagText.Foreground = BrushFromHex("#A8C4B2");
                    else if (res.Status == "warn") _diagText.Foreground = BrushFromHex("#C2A679");
                    else _diagText.Foreground = BrushFromHex("#DEDAD2");

                    AppDiagDialog dlg = new AppDiagDialog(
                        this,
                        res,
                        _flatBtnTemplate,
                        delegate() { return CallAppDiagnose(appId); },
                        delegate()
                        {
                            Interlocked.Increment(ref _statusEpoch);
                            AppAutoFixResult fix = CallAppAutoFix(appId);
                            if (fix == null || !fix.Ok)
                            {
                                return null;
                            }
                            string launchErr = "";
                            if (fix.Relaunch && !string.IsNullOrEmpty(fix.Exe) && File.Exists(fix.Exe))
                            {
                                try
                                {
                                    LaunchAppProcess(fix.Exe, fix.Mode, fix.Port, fix.HttpPort);
                                    Thread.Sleep(2500);
                                }
                                catch (Exception lex)
                                {
                                    launchErr = lex.Message;
                                }
                            }
                            AppDiagResult after = CallAppDiagnose(appId);
                            this.Dispatcher.BeginInvoke(new Action(delegate()
                            {
                                if (_allowClose) return;
                                if (!string.IsNullOrEmpty(launchErr))
                                {
                                    _diagText.Text = appName + " настроен, но не удалось перезапустить: " + launchErr;
                                    _diagText.Foreground = BrushFromHex("#C2A679");
                                }
                                else if (after != null && after.Ok)
                                {
                                    _diagText.Text = appName + ": " + after.Summary;
                                    if (after.Status == "ok") _diagText.Foreground = BrushFromHex("#A8C4B2");
                                    else if (after.Status == "warn") _diagText.Foreground = BrushFromHex("#C2A679");
                                    else _diagText.Foreground = BrushFromHex("#DEDAD2");
                                }
                                PollStatusAsync();
                            }));
                            return after;
                        });
                    try
                    {
                        dlg.ShowDialog();
                    }
                    finally
                    {
                        _diagDialogInFlight = false;
                    }
                }));
            });
        }

        private static AppEntry FindAppByExe(List<AppEntry> apps, string exePath)
        {
            if (apps == null || string.IsNullOrEmpty(exePath)) return null;
            string leaf = System.IO.Path.GetFileName(exePath);
            foreach (AppEntry a in apps)
            {
                if (string.Equals(a.Exe, exePath, StringComparison.OrdinalIgnoreCase) ||
                    string.Equals(System.IO.Path.GetFileName(a.Exe ?? ""), leaf, StringComparison.OrdinalIgnoreCase))
                {
                    return a;
                }
            }
            return null;
        }

        private static void TryConfigureGeckoUserJs(string exePath, int socksPort, bool enable)
        {
            try
            {
                string leaf = System.IO.Path.GetFileName(exePath).ToLowerInvariant();
                string roaming = Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData);
                string profilesRoot = null;
                if (leaf == "firefox.exe") profilesRoot = System.IO.Path.Combine(roaming, @"Mozilla\Firefox\Profiles");
                else if (leaf == "zen.exe") profilesRoot = System.IO.Path.Combine(roaming, @"zen\Profiles");
                else if (leaf == "librewolf.exe") profilesRoot = System.IO.Path.Combine(roaming, @"librewolf\Profiles");
                else if (leaf == "waterfox.exe") profilesRoot = System.IO.Path.Combine(roaming, @"Waterfox\Profiles");
                else if (leaf == "floorp.exe") profilesRoot = System.IO.Path.Combine(roaming, @"Floorp\Profiles");
                if (string.IsNullOrEmpty(profilesRoot) || !Directory.Exists(profilesRoot)) return;

                string[] dirs = Directory.GetDirectories(profilesRoot);
                UTF8Encoding utf8 = new UTF8Encoding(false);
                foreach (string dir in dirs)
                {
                    string userJs = System.IO.Path.Combine(dir, "user.js");
                    string existing = File.Exists(userJs) ? File.ReadAllText(userJs, utf8) : "";
                    string cleaned = Regex.Replace(existing, @"(?s)\r?\n?// --- UnityMeshVPN Start ---.*?// --- UnityMeshVPN End ---\r?\n?", "");
                    if (enable && socksPort > 0)
                    {
                        StringBuilder block = new StringBuilder();
                        if (!string.IsNullOrEmpty(cleaned) && !cleaned.EndsWith("\n")) block.Append("\r\n");
                        block.Append("// --- UnityMeshVPN Start ---\r\n");
                        block.Append("user_pref(\"network.proxy.type\", 1);\r\n");
                        block.Append("user_pref(\"network.proxy.socks\", \"127.0.0.1\");\r\n");
                        block.Append("user_pref(\"network.proxy.socks_port\", " + socksPort + ");\r\n");
                        block.Append("user_pref(\"network.proxy.socks_version\", 5);\r\n");
                        block.Append("user_pref(\"network.proxy.socks_remote_dns\", true);\r\n");
                        block.Append("user_pref(\"network.proxy.no_proxies_on\", \"localhost, 127.0.0.1, 192.168.0.0/16, 10.0.0.0/8\");\r\n");
                        block.Append("user_pref(\"media.peerconnection.ice.default_address_only\", true);\r\n");
                        block.Append("user_pref(\"media.peerconnection.ice.no_host\", true);\r\n");
                        block.Append("user_pref(\"media.peerconnection.ice.proxy_only_if_behind_proxy\", true);\r\n");
                        block.Append("user_pref(\"network.trr.mode\", 5);\r\n");
                        block.Append("// --- UnityMeshVPN End ---\r\n");
                        File.WriteAllText(userJs, cleaned + block.ToString(), utf8);
                    }
                    else if (File.Exists(userJs))
                    {
                        if (string.IsNullOrWhiteSpace(cleaned))
                        {
                            File.Delete(userJs);
                        }
                        else
                        {
                            File.WriteAllText(userJs, cleaned, utf8);
                        }
                    }
                }
            }
            catch { }
        }

        private static void AddRoundedRectPath(System.Drawing.Drawing2D.GraphicsPath path, float x, float y, float w, float h, float r)
        {
            float d = r * 2f;
            path.AddArc(x, y, d, d, 180f, 90f);
            path.AddArc(x + w - d, y, d, d, 270f, 90f);
            path.AddArc(x + w - d, y + h - d, d, d, 0f, 90f);
            path.AddArc(x, y + h - d, d, d, 90f, 90f);
            path.CloseFigure();
        }

        private System.Drawing.Icon BuildHexMeshTrayIcon(System.Drawing.Color accentColor, System.Drawing.Color nodeBrightColor,
            System.Drawing.Color frameColor, bool showHalo, out IntPtr hIcon)
        {
            using (Bitmap bmp = new Bitmap(32, 32, System.Drawing.Imaging.PixelFormat.Format32bppArgb))
            using (Graphics g = Graphics.FromImage(bmp))
            {
                g.SmoothingMode = System.Drawing.Drawing2D.SmoothingMode.AntiAlias;
                g.PixelOffsetMode = System.Drawing.Drawing2D.PixelOffsetMode.HighQuality;
                g.Clear(System.Drawing.Color.Transparent);

                using (System.Drawing.SolidBrush bg = new System.Drawing.SolidBrush(System.Drawing.Color.FromArgb(255, 24, 26, 29)))
                using (System.Drawing.Pen bdPen = new System.Drawing.Pen(System.Drawing.Color.FromArgb(255, 52, 58, 67), 1.1f))
                using (System.Drawing.Drawing2D.GraphicsPath squircle = new System.Drawing.Drawing2D.GraphicsPath())
                {
                    AddRoundedRectPath(squircle, 1f, 1f, 29f, 29f, 6.8f);
                    g.FillPath(bg, squircle);
                    g.DrawPath(bdPen, squircle);
                }

                System.Drawing.PointF c = new System.Drawing.PointF(15.5f, 15.5f);
                System.Drawing.PointF pTop = new System.Drawing.PointF(15.5f, 5.5f);
                System.Drawing.PointF pTopRight = new System.Drawing.PointF(24.2f, 10.5f);
                System.Drawing.PointF pBotRight = new System.Drawing.PointF(24.2f, 20.5f);
                System.Drawing.PointF pBot = new System.Drawing.PointF(15.5f, 25.5f);
                System.Drawing.PointF pBotLeft = new System.Drawing.PointF(6.8f, 20.5f);
                System.Drawing.PointF pTopLeft = new System.Drawing.PointF(6.8f, 10.5f);

                using (System.Drawing.Pen fp = new System.Drawing.Pen(frameColor, 1.7f))
                {
                    fp.StartCap = System.Drawing.Drawing2D.LineCap.Round;
                    fp.EndCap = System.Drawing.Drawing2D.LineCap.Round;
                    fp.LineJoin = System.Drawing.Drawing2D.LineJoin.Round;
                    g.DrawPolygon(fp, new System.Drawing.PointF[] { pTop, pTopRight, pBotRight, pBot, pBotLeft, pTopLeft });
                    g.DrawLine(fp, pTopLeft, c);
                    g.DrawLine(fp, pBot, c);
                }

                using (System.Drawing.SolidBrush fb = new System.Drawing.SolidBrush(frameColor))
                {
                    System.Drawing.PointF[] outerNodes = new System.Drawing.PointF[] { pTop, pTopLeft, pBotLeft, pBot, pBotRight };
                    foreach (System.Drawing.PointF np in outerNodes)
                    {
                        g.FillEllipse(fb, np.X - 1.45f, np.Y - 1.45f, 2.9f, 2.9f);
                    }
                }

                using (System.Drawing.Pen ap = new System.Drawing.Pen(accentColor, 2.3f))
                {
                    ap.StartCap = System.Drawing.Drawing2D.LineCap.Round;
                    ap.EndCap = System.Drawing.Drawing2D.LineCap.Round;
                    g.DrawLine(ap, c, pTopRight);
                }

                if (showHalo)
                {
                    using (System.Drawing.SolidBrush hb = new System.Drawing.SolidBrush(System.Drawing.Color.FromArgb(72, accentColor)))
                    {
                        g.FillEllipse(hb, pTopRight.X - 3.9f, pTopRight.Y - 3.9f, 7.8f, 7.8f);
                    }
                }

                using (System.Drawing.SolidBrush cb = new System.Drawing.SolidBrush(accentColor))
                using (System.Drawing.SolidBrush tb = new System.Drawing.SolidBrush(nodeBrightColor))
                {
                    g.FillEllipse(cb, c.X - 2.0f, c.Y - 2.0f, 4.0f, 4.0f);
                    g.FillEllipse(tb, pTopRight.X - 2.4f, pTopRight.Y - 2.4f, 4.8f, 4.8f);
                }

                hIcon = bmp.GetHicon();
                return System.Drawing.Icon.FromHandle(hIcon);
            }
        }

        private void InitTrayIcon()
        {
            System.Drawing.Color frameActive = System.Drawing.Color.FromArgb(255, 222, 218, 210);
            System.Drawing.Color frameMuted = System.Drawing.Color.FromArgb(255, 148, 154, 162);
            _icoOn = BuildHexMeshTrayIcon(
                System.Drawing.Color.FromArgb(255, 124, 158, 137),
                System.Drawing.Color.FromArgb(255, 168, 196, 178),
                frameActive,
                true,
                out _hIcoOn);
            _icoOff = BuildHexMeshTrayIcon(
                System.Drawing.Color.FromArgb(255, 108, 114, 122),
                System.Drawing.Color.FromArgb(255, 132, 138, 146),
                frameMuted,
                false,
                out _hIcoOff);
            _icoWarn = BuildHexMeshTrayIcon(
                System.Drawing.Color.FromArgb(255, 194, 166, 121),
                System.Drawing.Color.FromArgb(255, 224, 200, 158),
                frameActive,
                true,
                out _hIcoWarn);

            MatteTrayMenuRenderer trayRenderer = new MatteTrayMenuRenderer();
            System.Drawing.Color trayBg = System.Drawing.Color.FromArgb(24, 26, 29);
            System.Drawing.Color trayFg = System.Drawing.Color.FromArgb(222, 218, 210);

            WinForms.ContextMenuStrip menu = new WinForms.ContextMenuStrip();
            menu.Renderer = trayRenderer;
            menu.BackColor = trayBg;
            menu.ForeColor = trayFg;
            menu.ShowImageMargin = true;
            menu.Padding = new WinForms.Padding(3, 4, 3, 4);
            _trayMenuFont = new System.Drawing.Font("Segoe UI", 9.2f);
            menu.Font = _trayMenuFont;

            WinForms.ToolStripMenuItem openItem = new WinForms.ToolStripMenuItem("Открыть UnityMesh VPN");
            _trayOpenItemFont = new System.Drawing.Font("Segoe UI", 9.2f, System.Drawing.FontStyle.Bold);
            openItem.Font = _trayOpenItemFont;
            openItem.Click += delegate { Dispatcher.BeginInvoke(new Action(ShowAndActivate)); };

            _trayToggleItem = new WinForms.ToolStripMenuItem("Включить VPN");
            _trayToggleItem.Click += delegate { Dispatcher.BeginInvoke(new Action(ToggleVpnFromMenu)); };

            _trayReconnectItem = new WinForms.ToolStripMenuItem("Переподключить");
            _trayReconnectItem.Click += delegate { Dispatcher.BeginInvoke(new Action(TriggerReconnect)); };

            _trayChannelMenu = new WinForms.ToolStripMenuItem("Канал подключения");
            _trayChannelMenu.DropDown.Renderer = trayRenderer;
            _trayChannelMenu.DropDown.BackColor = trayBg;
            _trayChannelMenu.DropDown.ForeColor = trayFg;
            _trayChannelMenu.DropDown.Padding = new WinForms.Padding(3, 4, 3, 4);
            _trayDropDownFont = new System.Drawing.Font("Segoe UI", 9.2f);
            _trayChannelMenu.DropDown.Font = _trayDropDownFont;
            _trayChannelItems.Clear();
            string[,] trayChans = new string[,]
            {
                { "auto",        "Авто (приоритет :443 / UDP)" },
                { "xhttp-443",   "XHTTP :443 (TLS)" },
                { "hy2-udp",     "Hysteria2 (UDP)" },
                { "vision-443",  "Vision :443 (Reality)" },
                { "xhttp-8443",  "XHTTP :8443 (Резерв)" },
                { "ws-80",       "WS :80 (HTTP Резерв)" },
                { "mobile-2083", "Mobile :2083 (Обход БС)" }
            };
            for (int i = 0; i < trayChans.GetLength(0); i++)
            {
                string cid = trayChans[i, 0];
                string cname = trayChans[i, 1];
                WinForms.ToolStripMenuItem ci = new WinForms.ToolStripMenuItem(cname);
                ci.Click += delegate
                {
                    Dispatcher.BeginInvoke(new Action(delegate()
                    {
                        if (_exiting || _allowClose || _actionInFlight || _lastStatus == null || !_lastStatus.Online) return;
                        string payload = "{\"profile\":\"" + EscapeJson(cid) + "\"}";
                        RunActionPost("/config/profile", payload, "Смена канала...", "Применяем канал подключения...");
                    }));
                };
                _trayChannelItems[cid] = ci;
                _trayChannelMenu.DropDownItems.Add(ci);
            }

            _trayFullVpnItem = new WinForms.ToolStripMenuItem("Полный VPN (все приложения)");
            _trayFullVpnItem.Click += delegate
            {
                Dispatcher.BeginInvoke(new Action(delegate()
                {
                    if (_exiting || _allowClose || _actionInFlight || _fullVpnInFlight || _lastStatus == null || !_lastStatus.Online) return;
                    bool nextFull = !_lastStatus.FullVpn;
                    RunActionPost(nextFull ? "/config/full_vpn/on" : "/config/full_vpn/off", null,
                        nextFull ? "Включаем Полный VPN..." : "Выключаем Полный VPN...",
                        "Перестраиваем маршруты TUN и Xray...");
                }));
            };

            _trayBypassRuItem = new WinForms.ToolStripMenuItem("Сайты РФ напрямую");
            _trayBypassRuItem.Click += delegate
            {
                Dispatcher.BeginInvoke(new Action(delegate()
                {
                    if (_exiting || _allowClose || _actionInFlight || _bypassRuInFlight || _lastStatus == null || !_lastStatus.Online) return;
                    bool nextBypass = !_lastStatus.BypassRu;
                    RunActionPost(nextBypass ? "/config/bypass_ru/on" : "/config/bypass_ru/off", null,
                        nextBypass ? "Обход РФ..." : "Отключаем обход РФ...",
                        "Перестраиваем маршруты Xray...");
                }));
            };

            WinForms.ToolStripMenuItem updateItem = new WinForms.ToolStripMenuItem("Обновить UnityMesh VPN");
            updateItem.Click += delegate
            {
                Dispatcher.BeginInvoke(new Action(delegate()
                {
                    if (_exiting || _allowClose) return;
                    LaunchUpdater();
                }));
            };

            WinForms.ToolStripMenuItem exitItem = new WinForms.ToolStripMenuItem("Выключить VPN и выйти");
            exitItem.Click += delegate { Dispatcher.BeginInvoke(new Action(ExitApplication)); };

            menu.Items.Add(openItem);
            menu.Items.Add(_trayToggleItem);
            menu.Items.Add(_trayReconnectItem);
            menu.Items.Add(_trayChannelMenu);
            menu.Items.Add(_trayFullVpnItem);
            menu.Items.Add(_trayBypassRuItem);
            menu.Items.Add(new WinForms.ToolStripSeparator());
            menu.Items.Add(updateItem);
            menu.Items.Add(exitItem);

            _trayIcon = new WinForms.NotifyIcon();
            _trayIcon.Icon = _icoWarn;
            _trayIcon.Text = "UnityMesh VPN";
            _trayIcon.ContextMenuStrip = menu;
            _trayIcon.Visible = true;
            _trayIcon.MouseClick += delegate(object sender, WinForms.MouseEventArgs e)
            {
                if (_exiting || _allowClose) return;
                if (e.Button == WinForms.MouseButtons.Left)
                {
                    Dispatcher.BeginInvoke(new Action(ShowAndActivate));
                }
                else if (e.Button == WinForms.MouseButtons.Middle)
                {
                    Dispatcher.BeginInvoke(new Action(ToggleVpnFromTrayOrHotkey));
                }
            };
        }

        private void EnsureWin32WindowIconsLoaded()
        {
            if (_winIconBig != null && _winIconSmall != null) return;
            try
            {
                if (File.Exists(AppIcoPath))
                {
                    byte[] icoBytes = File.ReadAllBytes(AppIcoPath);
                    using (MemoryStream msBig = new MemoryStream(icoBytes))
                    using (MemoryStream msSmall = new MemoryStream(icoBytes))
                    {
                        if (_winIconBig == null) _winIconBig = new System.Drawing.Icon(msBig, 48, 48);
                        if (_winIconSmall == null) _winIconSmall = new System.Drawing.Icon(msSmall, 16, 16);
                    }
                    return;
                }
            }
            catch { }

            try
            {
                using (System.Drawing.Icon exeIco = System.Drawing.Icon.ExtractAssociatedIcon(System.Reflection.Assembly.GetExecutingAssembly().Location))
                {
                    if (exeIco != null)
                    {
                        if (_winIconBig == null) _winIconBig = new System.Drawing.Icon(exeIco, 48, 48);
                        if (_winIconSmall == null) _winIconSmall = new System.Drawing.Icon(exeIco, 16, 16);
                    }
                }
            }
            catch { }
        }

        private void ApplyWin32WindowIcons(IntPtr hwnd)
        {
            if (hwnd == IntPtr.Zero) return;
            try
            {
                EnsureWin32WindowIconsLoaded();
                if (_winIconBig != null) SendMessage(hwnd, WM_SETICON, new IntPtr(ICON_BIG), _winIconBig.Handle);
                if (_winIconSmall != null) SendMessage(hwnd, WM_SETICON, new IntPtr(ICON_SMALL), _winIconSmall.Handle);
            }
            catch { }
        }

        private void SyncShortcutIconsAsync()
        {
            Thread t = new Thread(delegate()
            {
                object shell = null;
                try
                {
                    if (!File.Exists(AppIcoPath)) return;
                    byte[] icoBytes = File.ReadAllBytes(AppIcoPath);
                    string sha8;
                    using (System.Security.Cryptography.SHA256 sha = System.Security.Cryptography.SHA256.Create())
                    {
                        byte[] hash = sha.ComputeHash(icoBytes);
                        StringBuilder sb = new StringBuilder(8);
                        for (int i = 0; i < 4; i++) sb.Append(hash[i].ToString("x2"));
                        sha8 = sb.ToString();
                    }

                    string localApp = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
                    if (string.IsNullOrEmpty(localApp)) return;
                    string iconsDir = System.IO.Path.Combine(System.IO.Path.Combine(localApp, "UnityMeshVPN-Updater"), "icons");
                    Directory.CreateDirectory(iconsDir);

                    string verIcoPath = System.IO.Path.Combine(iconsDir, "app-" + sha8 + ".ico");
                    bool wroteNewIcon = false;
                    if (!File.Exists(verIcoPath) || new FileInfo(verIcoPath).Length != icoBytes.Length)
                    {
                        File.WriteAllBytes(verIcoPath, icoBytes);
                        wroteNewIcon = true;
                    }

                    foreach (string oldIco in Directory.GetFiles(iconsDir, "app-*.ico"))
                    {
                        if (!string.Equals(oldIco, verIcoPath, StringComparison.OrdinalIgnoreCase))
                        {
                            try { File.Delete(oldIco); } catch { }
                        }
                    }

                    string desiredLoc = verIcoPath + ",0";
                    Type shellType = Type.GetTypeFromProgID("WScript.Shell");
                    if (shellType == null) return;
                    shell = Activator.CreateInstance(shellType);

                    List<string> candidates = new List<string>();
                    string desktop = Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory);
                    string programs = Environment.GetFolderPath(Environment.SpecialFolder.Programs);
                    string appData = Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData);

                    if (!string.IsNullOrEmpty(desktop)) candidates.Add(System.IO.Path.Combine(desktop, "UnityMesh VPN.lnk"));
                    if (!string.IsNullOrEmpty(programs))
                    {
                        candidates.Add(System.IO.Path.Combine(programs, "UnityMesh VPN.lnk"));
                        candidates.Add(System.IO.Path.Combine(programs, "Обновить UnityMesh VPN.lnk"));
                        candidates.Add(System.IO.Path.Combine(programs, "Удалить UnityMesh VPN.lnk"));
                    }
                    if (!string.IsNullOrEmpty(appData))
                    {
                        string pinnedDir = System.IO.Path.Combine(appData, @"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar");
                        if (Directory.Exists(pinnedDir))
                        {
                            foreach (string pLnk in Directory.GetFiles(pinnedDir, "*.lnk"))
                            {
                                candidates.Add(pLnk);
                            }
                        }
                    }

                    bool anyChanged = wroteNewIcon;
                    foreach (string lnkPath in candidates)
                    {
                        if (string.IsNullOrEmpty(lnkPath) || !File.Exists(lnkPath)) continue;
                        object sc = null;
                        try
                        {
                            sc = shellType.InvokeMember("CreateShortcut", System.Reflection.BindingFlags.InvokeMethod, null, shell, new object[] { lnkPath });
                            if (sc == null) continue;
                            Type scType = sc.GetType();
                            string target = Convert.ToString(scType.InvokeMember("TargetPath", System.Reflection.BindingFlags.GetProperty, null, sc, null)) ?? "";
                            string args = Convert.ToString(scType.InvokeMember("Arguments", System.Reflection.BindingFlags.GetProperty, null, sc, null)) ?? "";
                            bool isOurs = target.EndsWith("\\UnityMeshVPN.exe", StringComparison.OrdinalIgnoreCase) ||
                                          target.IndexOf("UnityMeshVPN", StringComparison.OrdinalIgnoreCase) >= 0 ||
                                          args.IndexOf("update-from-github.ps1", StringComparison.OrdinalIgnoreCase) >= 0;
                            if (!isOurs) continue;

                            string curIcon = Convert.ToString(scType.InvokeMember("IconLocation", System.Reflection.BindingFlags.GetProperty, null, sc, null)) ?? "";
                            if (!string.Equals(curIcon, desiredLoc, StringComparison.OrdinalIgnoreCase))
                            {
                                scType.InvokeMember("IconLocation", System.Reflection.BindingFlags.SetProperty, null, sc, new object[] { desiredLoc });
                                scType.InvokeMember("Save", System.Reflection.BindingFlags.InvokeMethod, null, sc, null);
                                anyChanged = true;
                            }
                        }
                        catch { }
                        finally
                        {
                            if (sc != null) { try { Marshal.ReleaseComObject(sc); } catch { } }
                        }
                    }

                    if (anyChanged)
                    {
                        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, IntPtr.Zero, IntPtr.Zero);
                    }
                }
                catch { }
                finally
                {
                    if (shell != null) { try { Marshal.ReleaseComObject(shell); } catch { } }
                }
            });
            t.IsBackground = true;
            t.SetApartmentState(ApartmentState.STA);
            t.Start();
        }

        private void InitializeGlobalHotkey()
        {
            try
            {
                IntPtr hwnd = new WindowInteropHelper(this).EnsureHandle();
                _hotkeyHwnd = hwnd;
                if (_hwndSource == null && hwnd != IntPtr.Zero)
                {
                    _hwndSource = HwndSource.FromHwnd(hwnd);
                    if (_hwndSource != null)
                    {
                        _hwndSource.AddHook(WndProc);
                    }
                }
                SyncGlobalHotkey();
                ApplyWin32WindowIcons(hwnd);
            }
            catch { }
        }

        private void SyncGlobalHotkey()
        {
            if (_hotkeyHwnd == IntPtr.Zero) return;
            try
            {
                if (_hotkeyRegistered)
                {
                    UnregisterHotKey(_hotkeyHwnd, HOTKEY_TOGGLE_ID);
                    _hotkeyRegistered = false;
                }
                if (_hotkeyEnabled)
                {
                    _hotkeyRegistered = RegisterHotKey(_hotkeyHwnd, HOTKEY_TOGGLE_ID, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, VK_V);
                }
            }
            catch { }
        }

        private IntPtr WndProc(IntPtr hwnd, int msg, IntPtr wParam, IntPtr lParam, ref bool handled)
        {
            if (msg == WM_HOTKEY && wParam.ToInt32() == HOTKEY_TOGGLE_ID)
            {
                handled = true;
                if (_exiting || _allowClose) return IntPtr.Zero;
                Dispatcher.BeginInvoke(new Action(ToggleVpnFromTrayOrHotkey));
            }
            return IntPtr.Zero;
        }

        private void StartShowListener()
        {
            if (_showEvent == null) return;
            Thread t = new Thread(delegate()
            {
                while (!_allowClose)
                {
                    bool signaled = false;
                    try
                    {
                        signaled = _showEvent.WaitOne(500);
                    }
                    catch (ObjectDisposedException)
                    {
                        break;
                    }
                    catch
                    {
                        break;
                    }
                    if (signaled)
                    {
                        if (_allowClose) break;
                        try
                        {
                            this.Dispatcher.BeginInvoke(new Action(ShowAndActivate));
                        }
                        catch { }
                    }
                }
            });
            t.IsBackground = true;
            t.Start();
        }

        public void ShowAndActivate()
        {
            if (_exiting || _allowClose) return;
            bool wasHidden = !IsWindowActivelyShown();
            this.ShowInTaskbar = true;
            if (!this.IsVisible)
            {
                this.Show();
            }
            this.Visibility = Visibility.Visible;
            if (this.WindowState == WindowState.Minimized)
            {
                this.WindowState = WindowState.Normal;
            }
            try
            {
                IntPtr hwnd = new WindowInteropHelper(this).Handle;
                if (hwnd != IntPtr.Zero)
                {
                    if (IsIconic(hwnd))
                    {
                        ShowWindow(hwnd, SW_RESTORE);
                    }
                    ApplyWin32WindowIcons(hwnd);
                    SetForegroundWindow(hwnd);
                }
            }
            catch { }
            this.Activate();
            this.Topmost = true;
            this.Topmost = false;
            this.Focus();
            UpdatePollCadence(true);

            if (wasHidden && _rootCard != null && _rootTranslate != null)
            {
                Duration opDur = new Duration(TimeSpan.FromMilliseconds(180));
                Duration movDur = new Duration(TimeSpan.FromMilliseconds(240));
                QuinticEase ease = CreateQuinticEase();

                DoubleAnimation opAnim = new DoubleAnimation(0.0, 1.0, opDur);
                opAnim.EasingFunction = ease;
                _rootCard.BeginAnimation(UIElement.OpacityProperty, opAnim);

                DoubleAnimation yAnim = new DoubleAnimation(12.0, 0.0, movDur);
                yAnim.EasingFunction = ease;
                _rootTranslate.BeginAnimation(TranslateTransform.YProperty, yAnim);

                if (_rootScale != null)
                {
                    DoubleAnimation sxAnim = new DoubleAnimation(0.968, 1.0, movDur);
                    DoubleAnimation syAnim = new DoubleAnimation(0.968, 1.0, movDur);
                    sxAnim.EasingFunction = ease;
                    syAnim.EasingFunction = ease;
                    _rootScale.BeginAnimation(ScaleTransform.ScaleXProperty, sxAnim);
                    _rootScale.BeginAnimation(ScaleTransform.ScaleYProperty, syAnim);
                }
            }

            RenderRouteMap();
            UpdateTabIndicator(_activeTabIndex, false);
            SetHeroDotPulse(_actionInFlight);
        }

        private bool IsWindowActivelyShown()
        {
            return (this.Visibility == Visibility.Visible && this.WindowState != WindowState.Minimized);
        }

        private void UpdatePollCadence(bool triggerImmediateIfActive)
        {
            if (_pollTimer == null) return;
            bool active = IsWindowActivelyShown();
            TimeSpan target = TimeSpan.FromMilliseconds(active ? PollVisibleMs : PollHiddenMs);
            if (_pollTimer.Interval != target)
            {
                _pollTimer.Interval = target;
            }
            if (active && triggerImmediateIfActive)
            {
                PollStatusAsync();
            }
        }

        private void MainWindow_StateChanged(object sender, EventArgs e)
        {
            UpdatePollCadence(true);
            SetHeroDotPulse(_actionInFlight);
        }

        private void MainWindow_IsVisibleChanged(object sender, DependencyPropertyChangedEventArgs e)
        {
            UpdatePollCadence(this.IsVisible);
            SetHeroDotPulse(_actionInFlight);
            if (!this.IsVisible)
            {
                StopMapAnimTimer(true);
            }
        }

        private void MainWindow_Closing(object sender, System.ComponentModel.CancelEventArgs e)
        {
            if (!_allowClose && _minimizeToTray)
            {
                e.Cancel = true;
                this.ShowInTaskbar = false;
                this.Hide();
                UpdatePollCadence(false);
                SetHeroDotPulse(false);
                StopMapAnimTimer(true);
            }
            else if (!_allowClose && !_minimizeToTray)
            {
                e.Cancel = true;
                ShutdownWithVpnOff();
            }
            else
            {
                CleanupTray();
            }
        }

        public void PrepareForSessionEnd()
        {
            CleanupTray();
        }

        private void CleanupTray()
        {
            _allowClose = true;
            _mapAnimActive = false;
            _mapRippleActive = false;
            HookMapRendering(false);
            if (_hotkeyHwnd != IntPtr.Zero)
            {
                try { if (_hotkeyRegistered) UnregisterHotKey(_hotkeyHwnd, HOTKEY_TOGGLE_ID); } catch { }
                _hotkeyRegistered = false;
            }
            if (_hwndSource != null)
            {
                try { _hwndSource.RemoveHook(WndProc); } catch { }
                _hwndSource = null;
            }
            if (_pollTimer != null) _pollTimer.Stop();
            if (_bgUpdateTimer != null) _bgUpdateTimer.Stop();
            if (_trayIcon != null)
            {
                WinForms.ContextMenuStrip cms = _trayIcon.ContextMenuStrip;
                _trayIcon.ContextMenuStrip = null;
                _trayIcon.Visible = false;
                _trayIcon.Dispose();
                _trayIcon = null;
                if (cms != null)
                {
                    try { cms.Dispose(); } catch { }
                }
            }
            if (_trayMenuFont != null) { _trayMenuFont.Dispose(); _trayMenuFont = null; }
            if (_trayOpenItemFont != null) { _trayOpenItemFont.Dispose(); _trayOpenItemFont = null; }
            if (_trayDropDownFont != null) { _trayDropDownFont.Dispose(); _trayDropDownFont = null; }
            if (_icoOn != null) { _icoOn.Dispose(); _icoOn = null; }
            if (_icoOff != null) { _icoOff.Dispose(); _icoOff = null; }
            if (_icoWarn != null) { _icoWarn.Dispose(); _icoWarn = null; }
            if (_winIconBig != null) { _winIconBig.Dispose(); _winIconBig = null; }
            if (_winIconSmall != null) { _winIconSmall.Dispose(); _winIconSmall = null; }
            if (_hIcoOn != IntPtr.Zero) { DestroyIcon(_hIcoOn); _hIcoOn = IntPtr.Zero; }
            if (_hIcoOff != IntPtr.Zero) { DestroyIcon(_hIcoOff); _hIcoOff = IntPtr.Zero; }
            if (_hIcoWarn != IntPtr.Zero) { DestroyIcon(_hIcoWarn); _hIcoWarn = IntPtr.Zero; }
            if (_showEvent != null)
            {
                try { _showEvent.Set(); } catch { }
            }
        }

        private void ExitApplication()
        {
            ShutdownWithVpnOff();
        }

        private void ShutdownWithVpnOff()
        {
            if (_exiting) return;
            _exiting = true;
            _allowClose = true;
            _actionInFlight = true;
            if (_hotkeyHwnd != IntPtr.Zero)
            {
                try { if (_hotkeyRegistered) UnregisterHotKey(_hotkeyHwnd, HOTKEY_TOGGLE_ID); } catch { }
                _hotkeyRegistered = false;
            }
            if (_hwndSource != null)
            {
                try { _hwndSource.RemoveHook(WndProc); } catch { }
                _hwndSource = null;
            }

            bool needDisable = (_lastStatus != null && _lastStatus.Online && _lastStatus.VpnEnabled);
            if (!needDisable)
            {
                CleanupTray();
                WpfApplication.Current.Shutdown();
                return;
            }

            _powerButton.IsEnabled = false;
            _reconnectBtn.IsEnabled = false;
            _statusTitle.Text = "Отключение...";
            _statusTitle.Foreground = BrushFromHex("#D8C3A0");
            _statusSub.Text = "Выключаем VPN перед выходом";
            if (_trayIcon != null)
            {
                _trayIcon.Icon = _icoWarn;
                _trayIcon.Text = "UnityMesh VPN \u2014 Отключение...";
                _trayToggleItem.Enabled = false;
                _trayReconnectItem.Enabled = false;
            }

            Task.Factory.StartNew(delegate()
            {
                CallDaemonApi("POST", "/vpn/off", null, 20000);
            }).ContinueWith(delegate(Task t)
            {
                this.Dispatcher.BeginInvoke(new Action(delegate()
                {
                    CleanupTray();
                    WpfApplication.Current.Shutdown();
                }));
            });
        }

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
                    status.AiProxyEnabled = d.ContainsKey("ai_proxy_enabled") ? GetBool(d, "ai_proxy_enabled") : true;
                    status.AiProxyRunning = GetBool(d, "ai_proxy_running");
                    int aiP = GetInt(d, "ai_proxy_port");
                    status.AiProxyPort = (aiP > 0) ? aiP : 10892;
                    string aiProf = GetStr(d, "ai_proxy_profile");
                    status.AiProxyProfile = !string.IsNullOrEmpty(aiProf) ? aiProf : "xhttp-443";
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
                    if (_swAiProxy != null) _swAiProxy.IsEnabled = false;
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
            if (_swAiProxy != null && !_aiProxyInFlight && _swAiProxy.IsEnabled != controlsReady) _swAiProxy.IsEnabled = controlsReady;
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
                if (!_aiProxyInFlight && _swAiProxy != null)
                {
                    if (_swAiProxy.IsChecked != st.AiProxyEnabled) _swAiProxy.IsChecked = st.AiProxyEnabled;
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
            if (_swAiProxy != null) _swAiProxy.IsEnabled = false;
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
            bool isServerSwitchAction = ((path == "/config/profile" || path == "/vpn/reconnect") && _lastStatus != null && _lastStatus.VpnEnabled && IsWindowActivelyShown());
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

        private void PowerButton_Click(object sender, RoutedEventArgs e)
        {
            if (_exiting || _allowClose || _actionInFlight || _lastStatus == null || !_lastStatus.Online) return;
            if (_lastStatus.VpnEnabled)
            {
                RunActionPost("/vpn/off", null, "Отключение...", "Останавливаем Xray, Sing-Box, NRPT и прокси-политики");
            }
            else
            {
                RunActionPost("/vpn/on", null, "Подключение...", "Подбираем рабочий канал и запускаем туннель...");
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
            sb.AppendLine("Get-CimInstance Win32_Process -ErrorAction SilentlyContinue | Where-Object { $_.ExecutablePath -eq \"$base\\UnityMeshService.exe\" -or $_.ExecutablePath -eq \"$base\\bin\\xray.exe\" -or $_.ExecutablePath -eq \"$base\\bin\\sing-box.exe\" -or $_.ExecutablePath -like '*UnityMeshVPN*' -or ($_.CommandLine -and $_.CommandLine -like '*UnityMeshVPN*') } | ForEach-Object { if ($_.ProcessId -ne $PID) { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue } }");
            sb.AppendLine("foreach ($pn in @('UnityMeshService','xray','sing-box')) { Get-Process -Name $pn -ErrorAction SilentlyContinue | Where-Object { $_.Path -and $_.Path -like '*UnityMeshVPN*' } | Stop-Process -Force -ErrorAction SilentlyContinue }");
            sb.AppendLine("Get-DnsClientNrptRule -ErrorAction SilentlyContinue | Where-Object { $_.Comment -eq 'UnityMeshDiscord' } | Remove-DnsClientNrptRule -Force -ErrorAction SilentlyContinue");
            sb.AppendLine("foreach ($pk in @('HKLM:\\SOFTWARE\\Policies\\Microsoft\\Edge','HKLM:\\SOFTWARE\\Policies\\Google\\Chrome','HKLM:\\SOFTWARE\\Policies\\BraveSoftware\\Brave','HKLM:\\SOFTWARE\\Policies\\Vivaldi','HKLM:\\SOFTWARE\\Policies\\Chromium')) {");
            sb.AppendLine("  $o = Get-ItemProperty -Path $pk -Name 'ProxySettings' -ErrorAction SilentlyContinue");
            sb.AppendLine("  if ($o -and ([string]$o.ProxySettings -match '127\\.0\\.0\\.1:108\\d\\d')) { Remove-ItemProperty -Path $pk -Name 'ProxySettings','WebRtcIPHandling','WebRtcLocalhostIpHandling','DnsOverHttpsMode' -ErrorAction SilentlyContinue }");
            sb.AppendLine("}");
            sb.AppendLine("$wvKey = 'HKLM:\\SOFTWARE\\Policies\\Microsoft\\Edge\\WebView2\\AdditionalBrowserArguments'");
            sb.AppendLine("if (Test-Path -LiteralPath $wvKey) { $wv = Get-Item -LiteralPath $wvKey -ErrorAction SilentlyContinue; if ($wv) { foreach ($pn in @($wv.GetValueNames())) { if (-not [string]::IsNullOrWhiteSpace($pn)) { $wvVal = [string]$wv.GetValue($pn); if ($wvVal -match '127\\.0\\.0\\.1:10[89]\\d\\d') { Remove-ItemProperty -LiteralPath $wvKey -Name $pn -ErrorAction SilentlyContinue } } } } }");
            sb.AppendLine("try {");
            sb.AppendLine("  $wsh = New-Object -ComObject WScript.Shell");
            sb.AppendLine("  $scDirs = @('C:\\Users\\Public\\Desktop','C:\\ProgramData\\Microsoft\\Windows\\Start Menu\\Programs')");
            sb.AppendLine("  Get-ChildItem 'C:\\Users' -Directory -ErrorAction SilentlyContinue | ForEach-Object { $u = $_.FullName; $scDirs += \"$u\\Desktop\"; $scDirs += \"$u\\AppData\\Roaming\\Microsoft\\Windows\\Start Menu\\Programs\"; $scDirs += \"$u\\AppData\\Roaming\\Microsoft\\Internet Explorer\\Quick Launch\\User Pinned\\TaskBar\" }");
            sb.AppendLine("  foreach ($sd in $scDirs) { if (-not (Test-Path -LiteralPath $sd)) { continue }; Get-ChildItem -Path $sd -Filter '*.lnk' -Recurse -ErrorAction SilentlyContinue | ForEach-Object { try { $sc = $wsh.CreateShortcut($_.FullName); $m = [regex]::Match([string]$sc.Arguments, '^--launch-proxy\\s+\\d+\\s+\\d+\\s+\"([^\"]+)\"(?:\\s+(.*))?$'); if ([string]$sc.TargetPath -match '(?i)\\\\UnityMeshVPN\\.exe$' -and $m.Success) { $origExe = $m.Groups[1].Value.Trim().Trim('\"'); $origArgs = $m.Groups[2].Value.Trim(); $sc.TargetPath = $origExe; $sc.Arguments = $origArgs; $wDir = [System.IO.Path]::GetDirectoryName($origExe); if (-not [string]::IsNullOrWhiteSpace($wDir)) { $sc.WorkingDirectory = $wDir }; if (Test-Path -LiteralPath $origExe) { $sc.IconLocation = \"$origExe,0\" }; $sc.Save() } elseif ([string]$sc.Arguments -match '--proxy-server=\"socks5://127\\.0\\.0\\.1:108\\d\\d\"') { $cl = [regex]::Replace([string]$sc.Arguments, '--proxy-server=\"socks5://127\\.0\\.0\\.1:108\\d\\d\"\\s*', ''); $cl = [regex]::Replace($cl, '--proxy-bypass-list=\"[^\"]*\"\\s*', ''); $cl = [regex]::Replace($cl, '--force-webrtc-ip-handling-policy=\\S+\\s*', ''); $sc.Arguments = $cl.Trim(); $sc.Save() } } catch {} } }");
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
                        using (TcpClient tcp = new TcpClient())
                        {
                            IAsyncResult iar = tcp.BeginConnect(diagHost, diagPort, null, null);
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
            try { Process.Start("explorer.exe", LogsDir); } catch { }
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

            int aiPort = (_lastStatus != null && _lastStatus.AiProxyPort > 0) ? _lastStatus.AiProxyPort : 10892;
            string[,] opts = new string[,]
            {
                { "127.0.0.1:" + aiPort,          "AI Unlocker (выделенный)",  ":" + aiPort },
                { "http://127.0.0.1:" + aiPort,   "AI Unlocker (http://)",     "стабильный" },
                { "http://127.0.0.1:10813",       "HTTP главного VPN",         ":10813" },
                { "socks5://127.0.0.1:10808",     "SOCKS5 + UDP",              ":10808" },
                { "127.0.0.1:10813",              "Адрес HTTP главного VPN",   "IP:порт" },
                { "127.0.0.1:10808",              "Адрес SOCKS5",              "IP:порт" }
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
                Process.Start(psiBat);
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
                    " | CustomDirect=" + ((st.CustomDirectDomains != null) ? st.CustomDirectDomains.Count : 0) +
                    " | CustomProxy=" + ((st.CustomProxyDomains != null) ? st.CustomProxyDomains.Count : 0));
                sb.AppendLine("AI Proxy: enabled=" + st.AiProxyEnabled + " | running=" + st.AiProxyRunning +
                    " | port=" + st.AiProxyPort + " | profile=" + st.AiProxyProfile);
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
            string aiErrLog = System.IO.Path.Combine(LogsDir, "xray-ai.err.log");
            if (File.Exists(aiErrLog))
            {
                sb.AppendLine("");
                sb.AppendLine("--- xray-ai.err.log (tail 15) ---");
                sb.AppendLine(ReadLogTailSafe(aiErrLog, 15));
            }
            sb.AppendLine("");
            sb.AppendLine("--- sing-box.err.log (tail 15) ---");
            sb.AppendLine(ReadLogTailSafe(System.IO.Path.Combine(LogsDir, "sing-box.err.log"), 15));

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

        private void SwAiProxy_Changed(object sender, RoutedEventArgs e)
        {
            if (_updatingUi) return;
            bool enable = (_swAiProxy.IsChecked == true);
            if (_actionInFlight || _aiProxyInFlight)
            {
                _updatingUi = true;
                _swAiProxy.IsChecked = !enable;
                _updatingUi = false;
                return;
            }
            _aiProxyInFlight = true;
            Interlocked.Increment(ref _statusEpoch);
            _swAiProxy.IsEnabled = false;
            string apiPath = enable ? "/config/ai_proxy/on" : "/config/ai_proxy/off";
            Task.Factory.StartNew(delegate()
            {
                return CallDaemonApi("POST", apiPath, null, 15000);
            }).ContinueWith(delegate(Task<DaemonStatus> t)
            {
                this.Dispatcher.BeginInvoke(new Action(delegate()
                {
                    _aiProxyInFlight = false;
                    if (_allowClose) return;
                    DaemonStatus st = (t.Exception == null) ? t.Result : new DaemonStatus();
                    if (st.Online)
                    {
                        _diagText.Text = enable
                            ? ("Выделенный AI-прокси запущен на 127.0.0.1:" + st.AiProxyPort)
                            : "Выделенный AI-прокси остановлен";
                        _diagText.Foreground = BrushFromHex("#A8C4B2");
                        if (!_actionInFlight) ApplyStatus(st);
                    }
                    else
                    {
                        _updatingUi = true;
                        _swAiProxy.IsChecked = !enable;
                        _updatingUi = false;
                        if (!_actionInFlight)
                        {
                            bool canCtrl = (_lastStatus != null && _lastStatus.Online && !_lastStatus.Starting);
                            _swAiProxy.IsEnabled = canCtrl;
                        }
                        _diagText.Text = "Не удалось переключить AI-прокси: служба не ответила";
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
                    if (iar.AsyncWaitHandle.WaitOne(timeoutMs))
                    {
                        tcp.EndConnect(iar);
                        return true;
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
                    psi.EnvironmentVariables["NO_PROXY"] = "localhost,127.0.0.1,::1,[::1],192.168.0.0/16,10.0.0.0/8,172.16.0.0/12";
                    psi.EnvironmentVariables["no_proxy"] = "localhost,127.0.0.1,::1,[::1],192.168.0.0/16,10.0.0.0/8,172.16.0.0/12";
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
