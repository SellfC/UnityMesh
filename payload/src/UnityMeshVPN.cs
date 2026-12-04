using System;
using System.Collections;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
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

        public DaemonStatus()
        {
            CustomDirectDomains = new List<string>();
            CustomProxyDomains = new List<string>();
            Apps = new List<AppEntry>();
        }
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
            title.Foreground = MainWindow.BrushFromHex("#F8FAFC");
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
            browseBtn.Content = new TextBlock { Text = "Обзор...", Foreground = MainWindow.BrushFromHex("#E2E8F0"), FontSize = 12 };
            browseBtn.Background = MainWindow.BrushFromHex("#1D2436");
            browseBtn.BorderBrush = MainWindow.BrushFromHex("#33415E");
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
            domSub.Foreground = MainWindow.BrushFromHex("#64748B");
            domSub.FontSize = 10.8;
            domSub.Margin = new Thickness(0, 0, 0, 10);
            stack.Children.Add(domSub);

            // Auto-detected mode banner
            Border modeBox = new Border();
            modeBox.Background = MainWindow.BrushFromHex("#141F33");
            modeBox.BorderBrush = MainWindow.BrushFromHex("#283B5E");
            modeBox.BorderThickness = new Thickness(1);
            modeBox.CornerRadius = new CornerRadius(11);
            modeBox.Padding = new Thickness(10, 7, 10, 7);
            modeBox.Margin = new Thickness(0, 0, 0, 10);
            _modeHint = new TextBlock();
            _modeHint.Text = "Выберите .exe — способ проксирования определится автоматически";
            _modeHint.Foreground = MainWindow.BrushFromHex("#93C5FD");
            _modeHint.FontSize = 11.2;
            _modeHint.TextWrapping = TextWrapping.Wrap;
            modeBox.Child = _modeHint;
            stack.Children.Add(modeBox);

            _errorText = new TextBlock();
            _errorText.Foreground = MainWindow.BrushFromHex("#F87171");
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
            cancelBtn.Content = new TextBlock { Text = "Отмена", Foreground = MainWindow.BrushFromHex("#CBD5E1"), FontSize = 12.2 };
            cancelBtn.Background = MainWindow.BrushFromHex("#172033");
            cancelBtn.BorderBrush = MainWindow.BrushFromHex("#2C3B59");
            cancelBtn.BorderThickness = new Thickness(1);
            cancelBtn.Padding = new Thickness(10, 8, 10, 8);
            cancelBtn.Cursor = System.Windows.Input.Cursors.Hand;
            cancelBtn.Click += delegate { this.DialogResult = false; };
            Grid.SetColumn(cancelBtn, 0);

            WpfButton addBtn = new WpfButton();
            addBtn.Template = flatBtnTemplate;
            addBtn.Content = new TextBlock { Text = "Добавить в VPN", Foreground = MainWindow.BrushFromHex("#A7F3D0"), FontSize = 12.2, FontWeight = FontWeights.SemiBold };
            addBtn.Background = MainWindow.BrushFromHex("#123C2B");
            addBtn.BorderBrush = MainWindow.BrushFromHex("#22C55E");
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
            tb.Foreground = MainWindow.BrushFromHex("#CBD5E1");
            tb.FontSize = 11.8;
            tb.FontWeight = FontWeights.Medium;
            tb.Margin = new Thickness(0, 6, 0, 0);
            return tb;
        }

        private static WpfTextBox CreateDarkTextBox()
        {
            WpfTextBox tb = new WpfTextBox();
            tb.Background = MainWindow.BrushFromHex("#101829");
            tb.Foreground = MainWindow.BrushFromHex("#F1F5F9");
            tb.CaretBrush = MainWindow.BrushFromHex("#38BDF8");
            tb.BorderBrush = MainWindow.BrushFromHex("#263552");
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
            title.Foreground = MainWindow.BrushFromHex("#F8FAFC");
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
            presetLbl.Foreground = MainWindow.BrushFromHex("#94A3B8");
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
                chip.Content = new TextBlock { Text = label, Foreground = MainWindow.BrushFromHex("#CBD5E1"), FontSize = 11, FontWeight = FontWeights.Medium };
                chip.Background = MainWindow.BrushFromHex("#161D2E");
                chip.BorderBrush = MainWindow.BrushFromHex("#2A364F");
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
                capLbl.Foreground = MainWindow.BrushFromHex("#94A3B8");
                capLbl.FontSize = 11.2;
                capLbl.FontWeight = FontWeights.SemiBold;
                capLbl.VerticalAlignment = VerticalAlignment.Center;
                Grid.SetColumn(capLbl, 0);

                _captureBtn = new WpfButton();
                _captureBtn.Template = flatBtnTemplate;
                _captureBtn.Content = new TextBlock { Text = "\u25B6 Захват 30 с", Foreground = MainWindow.BrushFromHex("#93C5FD"), FontSize = 10.6, FontWeight = FontWeights.SemiBold };
                _captureBtn.Background = MainWindow.BrushFromHex("#162238");
                _captureBtn.BorderBrush = MainWindow.BrushFromHex("#3B82F6");
                _captureBtn.BorderThickness = new Thickness(1);
                _captureBtn.Padding = new Thickness(9, 3, 9, 3);
                _captureBtn.Cursor = System.Windows.Input.Cursors.Hand;
                _captureBtn.Click += delegate { ToggleDomainCapture(); };
                Grid.SetColumn(_captureBtn, 1);

                capHdr.Children.Add(capLbl);
                capHdr.Children.Add(_captureBtn);
                stack.Children.Add(capHdr);

                _captureContainer = new Border();
                _captureContainer.Background = MainWindow.BrushFromHex("#0D1422");
                _captureContainer.BorderBrush = MainWindow.BrushFromHex("#243352");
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
            directLbl.Foreground = MainWindow.BrushFromHex("#CBD5E1");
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
            directHint.Foreground = MainWindow.BrushFromHex("#64748B");
            directHint.FontSize = 10.6;
            directHint.TextWrapping = TextWrapping.Wrap;
            directHint.Margin = new Thickness(0, 0, 0, 10);
            stack.Children.Add(directHint);

            TextBlock proxyLbl = new TextBlock();
            proxyLbl.Text = "Всегда через VPN (исключения из \u00abСайты РФ напрямую\u00bb)";
            proxyLbl.Foreground = MainWindow.BrushFromHex("#CBD5E1");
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
            proxyHint.Foreground = MainWindow.BrushFromHex("#64748B");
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
            cancelBtn.Content = new TextBlock { Text = "Отмена", Foreground = MainWindow.BrushFromHex("#CBD5E1"), FontSize = 12.2 };
            cancelBtn.Background = MainWindow.BrushFromHex("#172033");
            cancelBtn.BorderBrush = MainWindow.BrushFromHex("#2C3B59");
            cancelBtn.BorderThickness = new Thickness(1);
            cancelBtn.Padding = new Thickness(10, 8, 10, 8);
            cancelBtn.Cursor = System.Windows.Input.Cursors.Hand;
            cancelBtn.Click += delegate { this.DialogResult = false; };
            Grid.SetColumn(cancelBtn, 0);

            WpfButton saveBtn = new WpfButton();
            saveBtn.Template = flatBtnTemplate;
            saveBtn.Content = new TextBlock { Text = "Сохранить", Foreground = MainWindow.BrushFromHex("#A7F3D0"), FontSize = 12.2, FontWeight = FontWeights.SemiBold };
            saveBtn.Background = MainWindow.BrushFromHex("#123C2B");
            saveBtn.BorderBrush = MainWindow.BrushFromHex("#22C55E");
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
            btn.Content = new TextBlock { Text = text, Foreground = MainWindow.BrushFromHex("#CBD5E1"), FontSize = 10.4, FontWeight = FontWeights.Medium };
            btn.Background = MainWindow.BrushFromHex("#162033");
            btn.BorderBrush = MainWindow.BrushFromHex("#283959");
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
                _targetProxyBtn.Background = MainWindow.BrushFromHex(_targetProxy ? "#132F21" : "#161D2E");
                _targetProxyBtn.BorderBrush = MainWindow.BrushFromHex(_targetProxy ? "#22C55E" : "#2A364F");
                TextBlock tb = _targetProxyBtn.Content as TextBlock;
                if (tb != null) tb.Foreground = MainWindow.BrushFromHex(_targetProxy ? "#86EFAC" : "#94A3B8");
            }
            if (_targetDirectBtn != null)
            {
                _targetDirectBtn.Background = MainWindow.BrushFromHex(!_targetProxy ? "#15253D" : "#161D2E");
                _targetDirectBtn.BorderBrush = MainWindow.BrushFromHex(!_targetProxy ? "#38BDF8" : "#2A364F");
                TextBlock tb = _targetDirectBtn.Content as TextBlock;
                if (tb != null) tb.Foreground = MainWindow.BrushFromHex(!_targetProxy ? "#BAE6FD" : "#94A3B8");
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
                kv.Key.Background = MainWindow.BrushFromHex(allIn ? (_targetProxy ? "#132F21" : "#15253D") : "#161D2E");
                kv.Key.BorderBrush = MainWindow.BrushFromHex(allIn ? (_targetProxy ? "#22C55E" : "#38BDF8") : "#2A364F");
                TextBlock ctb = kv.Key.Content as TextBlock;
                if (ctb != null) ctb.Foreground = MainWindow.BrushFromHex(allIn ? (_targetProxy ? "#86EFAC" : "#BAE6FD") : "#CBD5E1");
            }
        }

        private static WpfTextBox CreateMultilineDarkTextBox()
        {
            WpfTextBox tb = new WpfTextBox();
            tb.Background = MainWindow.BrushFromHex("#101829");
            tb.Foreground = MainWindow.BrushFromHex("#F1F5F9");
            tb.CaretBrush = MainWindow.BrushFromHex("#38BDF8");
            tb.BorderBrush = MainWindow.BrushFromHex("#263552");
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
                _captureBtn.Background = MainWindow.BrushFromHex("#2A1822");
                _captureBtn.BorderBrush = MainWindow.BrushFromHex("#F59E0B");
                TextBlock tb = _captureBtn.Content as TextBlock;
                if (tb != null)
                {
                    tb.Text = "\u23F9 Стоп (30 с)";
                    tb.Foreground = MainWindow.BrushFromHex("#FDE68A");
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
                _captureBtn.Background = MainWindow.BrushFromHex("#162238");
                _captureBtn.BorderBrush = MainWindow.BrushFromHex("#3B82F6");
                TextBlock tb = _captureBtn.Content as TextBlock;
                if (tb != null)
                {
                    tb.Text = "\u25B6 Захват 30 с";
                    tb.Foreground = MainWindow.BrushFromHex("#93C5FD");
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
            ph.Foreground = MainWindow.BrushFromHex("#64748B");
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
            dTb.Foreground = MainWindow.BrushFromHex("#E2E8F0");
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
            badge.Background = MainWindow.BrushFromHex(isProxy ? "#132F21" : "#15253D");
            TextBlock bTb = new TextBlock();
            bTb.Text = isProxy ? "VPN" : "Прямо";
            bTb.Foreground = MainWindow.BrushFromHex(isProxy ? "#4ADE80" : "#38BDF8");
            bTb.FontSize = 9.5;
            bTb.FontWeight = FontWeights.SemiBold;
            badge.Child = bTb;
            Grid.SetColumn(badge, 1);

            StackPanel btns = new StackPanel();
            btns.Orientation = WpfOrientation.Horizontal;
            WpfButton addVpnBtn = CreateCaptureActionPill("+ VPN", "#132F21", "#22C55E", "#86EFAC");
            addVpnBtn.Margin = new Thickness(0, 0, 4, 0);
            string capturedDom = dom;
            addVpnBtn.Click += delegate { AddCapturedDomain(capturedDom, true, addVpnBtn); };

            WpfButton addDirBtn = CreateCaptureActionPill("+ Прямо", "#15253D", "#38BDF8", "#BAE6FD");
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
            title.Foreground = MainWindow.BrushFromHex("#F8FAFC");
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
            box.Background = MainWindow.BrushFromHex("#0D1422");
            box.BorderBrush = MainWindow.BrushFromHex("#243352");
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
            _statusNote.Foreground = MainWindow.BrushFromHex("#94A3B8");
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

            _geoUpdateBtn = CreateActionBtn("Обновить базы РФ", "#162238", "#3B82F6", "#93C5FD", flatBtnTemplate);
            _geoUpdateBtn.Click += delegate { TriggerGeodataUpdate(); };
            Grid.SetColumn(_geoUpdateBtn, 0);

            _retryBtn = CreateActionBtn("Повторить", "#172033", "#2C3B59", "#CBD5E1", flatBtnTemplate);
            _retryBtn.Click += delegate { RunLeakCheckAsync(); };
            Grid.SetColumn(_retryBtn, 2);

            WpfButton closeBtn = CreateActionBtn("Закрыть", "#172033", "#2C3B59", "#CBD5E1", flatBtnTemplate);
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
            k.Foreground = MainWindow.BrushFromHex("#94A3B8");
            k.FontSize = 11.2;
            k.VerticalAlignment = VerticalAlignment.Center;
            Grid.SetColumn(k, 0);

            TextBlock v = new TextBlock();
            v.Text = initVal;
            v.Foreground = MainWindow.BrushFromHex("#E2E8F0");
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
                d.Background = MainWindow.BrushFromHex("#14FFFFFF");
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
            _statusNote.Foreground = MainWindow.BrushFromHex("#FBBF24");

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
                        _statusNote.Foreground = MainWindow.BrushFromHex("#F87171");
                        return;
                    }
                    try
                    {
                        JavaScriptSerializer ser = new JavaScriptSerializer();
                        Dictionary<string, object> d = ser.Deserialize<Dictionary<string, object>>(raw);
                        if (d == null) return;

                        bool vpnOn = d.ContainsKey("vpn_enabled") && Convert.ToBoolean(d["vpn_enabled"]);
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
                            _valVpnIp.Foreground = MainWindow.BrushFromHex("#94A3B8");
                        }
                        else if (!string.IsNullOrEmpty(vpnIp))
                        {
                            _valVpnIp.Text = string.IsNullOrEmpty(vpnLoc) ? vpnIp : (vpnIp + " (" + vpnLoc + ")");
                            _valVpnIp.Foreground = MainWindow.BrushFromHex("#4ADE80");
                        }
                        else
                        {
                            _valVpnIp.Text = "Не определился";
                            _valVpnIp.Foreground = MainWindow.BrushFromHex("#FBBF24");
                        }

                        if (!string.IsNullOrEmpty(dirIp))
                        {
                            _valDirectIp.Text = splitOk ? (dirIp + " (сплит ОК)") : dirIp;
                            _valDirectIp.Foreground = MainWindow.BrushFromHex(splitOk ? "#38BDF8" : "#FBBF24");
                        }
                        else
                        {
                            _valDirectIp.Text = "Не определился";
                            _valDirectIp.Foreground = MainWindow.BrushFromHex("#94A3B8");
                        }

                        _valDoh.Text = dohOk ? "Активна (Xray + TUN DoH)" : (vpnOn ? "Отключена" : "Только при включённом VPN");
                        _valDoh.Foreground = MainWindow.BrushFromHex(dohOk ? "#4ADE80" : (vpnOn ? "#F87171" : "#94A3B8"));

                        _valIpv6.Text = string.IsNullOrEmpty(v6Note) ? "OK" : v6Note;
                        _valIpv6.Foreground = MainWindow.BrushFromHex(v6State == "warn" ? "#FBBF24" : "#4ADE80");

                        string geoText = gsDate + " / " + giDate;
                        if (geoUpd) geoText += " (обновляется...)";
                        else if (geoRes == "up_to_date") geoText += " (свежие)";
                        else if (geoRes.StartsWith("updated:")) geoText += " (обновлены)";
                        _valGeo.Text = geoText;
                        _valGeo.Foreground = MainWindow.BrushFromHex(geoUpd ? "#FBBF24" : "#E2E8F0");

                        if (vpnOn && splitOk && dohOk && v6State != "warn")
                        {
                            _statusNote.Text = "Сплит-туннель работает чисто: зарубежный трафик выходит через " + vpnIp + ", сайты РФ идут напрямую без утечки DNS/IPv6.";
                            _statusNote.Foreground = MainWindow.BrushFromHex("#4ADE80");
                        }
                        else if (!vpnOn)
                        {
                            _statusNote.Text = "Включите VPN, чтобы проверить выходной IP туннеля и DoH.";
                            _statusNote.Foreground = MainWindow.BrushFromHex("#94A3B8");
                        }
                        else
                        {
                            _statusNote.Text = "Проверка завершена — обратите внимание на выделенные пункты выше.";
                            _statusNote.Foreground = MainWindow.BrushFromHex("#FBBF24");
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
            _statusNote.Foreground = MainWindow.BrushFromHex("#FBBF24");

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
                    if (!string.IsNullOrEmpty(raw))
                    {
                        try
                        {
                            JavaScriptSerializer ser = new JavaScriptSerializer();
                            Dictionary<string, object> d = ser.Deserialize<Dictionary<string, object>>(raw);
                            if (d != null && d.ContainsKey("message"))
                            {
                                _statusNote.Text = Convert.ToString(d["message"]) ?? "Запрос отправлен";
                            }
                            bool running = d != null && d.ContainsKey("running") && Convert.ToBoolean(d["running"]);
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
                        catch { }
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
            title.Foreground = MainWindow.BrushFromHex("#F8FAFC");
            title.FontSize = 14.5;
            title.FontWeight = FontWeights.SemiBold;
            title.TextTrimming = TextTrimming.CharacterEllipsis;
            titleCol.Children.Add(title);

            string modeLabel = string.IsNullOrEmpty(initial.Mode) ? "прокси" : initial.Mode;
            if (initial.Port > 0) modeLabel += " • :" + initial.Port;
            TextBlock sub = new TextBlock();
            sub.Text = modeLabel;
            sub.Foreground = MainWindow.BrushFromHex("#7D8CA6");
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
            _statusBadge.CornerRadius = new CornerRadius(11);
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
            _summaryText.Foreground = MainWindow.BrushFromHex("#E2E8F0");
            _summaryText.FontSize = 12;
            _summaryText.TextWrapping = TextWrapping.Wrap;
            _summaryText.Margin = new Thickness(0, 0, 0, 8);
            stack.Children.Add(_summaryText);

            Border hintBox = new Border();
            hintBox.Background = MainWindow.BrushFromHex("#121A2C");
            hintBox.BorderBrush = MainWindow.BrushFromHex("#243452");
            hintBox.BorderThickness = new Thickness(1);
            hintBox.CornerRadius = new CornerRadius(11);
            hintBox.Padding = new Thickness(10, 8, 10, 8);
            hintBox.Margin = new Thickness(0, 0, 0, 10);
            _hintText = new TextBlock();
            _hintText.Foreground = MainWindow.BrushFromHex("#94A3B8");
            _hintText.FontSize = 11.4;
            _hintText.TextWrapping = TextWrapping.Wrap;
            hintBox.Child = _hintText;
            stack.Children.Add(hintBox);

            _samplesLbl = new TextBlock();
            _samplesLbl.Text = "Примеры прямых подключений:";
            _samplesLbl.Foreground = MainWindow.BrushFromHex("#64748B");
            _samplesLbl.FontSize = 10.6;
            _samplesLbl.Margin = new Thickness(0, 0, 0, 3);
            stack.Children.Add(_samplesLbl);

            _samplesText = new TextBlock();
            _samplesText.Foreground = MainWindow.BrushFromHex("#FBBF24");
            _samplesText.FontSize = 11;
            _samplesText.TextWrapping = TextWrapping.Wrap;
            _samplesText.Margin = new Thickness(0, 0, 0, 10);
            stack.Children.Add(_samplesText);

            _fixBtn = new WpfButton();
            _fixBtn.Template = flatBtnTemplate;
            _fixBtn.Content = new TextBlock { Text = "Починить и перезапустить через VPN", Foreground = MainWindow.BrushFromHex("#A7F3D0"), FontSize = 12, FontWeight = FontWeights.SemiBold };
            _fixBtn.Background = MainWindow.BrushFromHex("#123C2B");
            _fixBtn.BorderBrush = MainWindow.BrushFromHex("#22C55E");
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
            _refreshBtn.Content = new TextBlock { Text = "\u21BB Повторить", Foreground = MainWindow.BrushFromHex("#CBD5E1"), FontSize = 12 };
            _refreshBtn.Background = MainWindow.BrushFromHex("#172033");
            _refreshBtn.BorderBrush = MainWindow.BrushFromHex("#2C3B59");
            _refreshBtn.BorderThickness = new Thickness(1);
            _refreshBtn.Padding = new Thickness(10, 8, 10, 8);
            _refreshBtn.Cursor = System.Windows.Input.Cursors.Hand;
            _refreshBtn.Click += RefreshBtn_Click;
            Grid.SetColumn(_refreshBtn, 0);

            WpfButton closeBtn = new WpfButton();
            closeBtn.Template = flatBtnTemplate;
            closeBtn.Content = new TextBlock { Text = "Закрыть", Foreground = MainWindow.BrushFromHex("#E2E8F0"), FontSize = 12, FontWeight = FontWeights.SemiBold };
            closeBtn.Background = MainWindow.BrushFromHex("#1A263D");
            closeBtn.BorderBrush = MainWindow.BrushFromHex("#33486E");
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
            b.Background = MainWindow.CreateFrozenVerticalGradient("#172238", "#11192B");
            b.BorderBrush = MainWindow.BrushFromHex("#253654");
            b.BorderThickness = new Thickness(1);
            b.CornerRadius = new CornerRadius(11);
            b.Padding = new Thickness(6, 6, 6, 6);

            StackPanel sp = new StackPanel();
            sp.HorizontalAlignment = WpfHorizontalAlignment.Center;
            TextBlock l = new TextBlock();
            l.Text = label;
            l.Foreground = MainWindow.BrushFromHex("#64748B");
            l.FontSize = 9;
            l.FontWeight = FontWeights.SemiBold;
            l.HorizontalAlignment = WpfHorizontalAlignment.Center;

            valTb = new TextBlock();
            valTb.Text = "0";
            valTb.Foreground = MainWindow.BrushFromHex("#E2E8F0");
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
            _tileProxyVal.Foreground = (r.ViaProxy > 0) ? MainWindow.BrushFromHex("#4ADE80") : MainWindow.BrushFromHex("#94A3B8");
            _tileTunVal.Text = r.ViaTun.ToString();
            _tileTunVal.Foreground = (r.ViaTun > 0) ? MainWindow.BrushFromHex("#4ADE80") : MainWindow.BrushFromHex("#94A3B8");
            _tileDirectVal.Text = r.Direct.ToString();
            _tileDirectVal.Foreground = (r.Direct > 0) ? MainWindow.BrushFromHex("#FBBF24") : MainWindow.BrushFromHex("#94A3B8");

            if (!r.Ok)
            {
                _statusBadge.Background = MainWindow.BrushFromHex("#2D1418");
                _statusBadge.BorderBrush = MainWindow.BrushFromHex("#EF4444");
                _statusBadgeText.Text = "Служба недоступна";
                _statusBadgeText.Foreground = MainWindow.BrushFromHex("#FCA5A5");
            }
            else if (r.Status == "ok")
            {
                _statusBadge.Background = MainWindow.BrushFromHex("#122D21");
                _statusBadge.BorderBrush = MainWindow.BrushFromHex("#22C55E");
                _statusBadgeText.Text = "\u2713 Трафик идёт через VPN";
                _statusBadgeText.Foreground = MainWindow.BrushFromHex("#4ADE80");
            }
            else if (r.Status == "warn")
            {
                _statusBadge.Background = MainWindow.BrushFromHex("#2B1D12");
                _statusBadge.BorderBrush = MainWindow.BrushFromHex("#F59E0B");
                _statusBadgeText.Text = "! Обнаружен прямой трафик в обход VPN";
                _statusBadgeText.Foreground = MainWindow.BrushFromHex("#FCD34D");
            }
            else if (r.Status == "off")
            {
                _statusBadge.Background = MainWindow.BrushFromHex("#1C2232");
                _statusBadge.BorderBrush = MainWindow.BrushFromHex("#475569");
                _statusBadgeText.Text = "VPN выключен";
                _statusBadgeText.Foreground = MainWindow.BrushFromHex("#CBD5E1");
            }
            else
            {
                _statusBadge.Background = MainWindow.BrushFromHex("#132033");
                _statusBadge.BorderBrush = MainWindow.BrushFromHex("#2E4870");
                _statusBadgeText.Text = "Нет активных внешних соединений";
                _statusBadgeText.Foreground = MainWindow.BrushFromHex("#7DD3FC");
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
            _statusBadge.Background = MainWindow.BrushFromHex("#132033");
            _statusBadge.BorderBrush = MainWindow.BrushFromHex("#38BDF8");
            _statusBadgeText.Text = "Чиним маршруты и перезапускаем программу...";
            _statusBadgeText.Foreground = MainWindow.BrushFromHex("#7DD3FC");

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
                        _statusBadge.Background = MainWindow.BrushFromHex("#2D1418");
                        _statusBadge.BorderBrush = MainWindow.BrushFromHex("#EF4444");
                        _statusBadgeText.Text = "Не удалось починить (служба не ответила или занята)";
                        _statusBadgeText.Foreground = MainWindow.BrushFromHex("#FCA5A5");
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
        private const int PollVisibleMs = 3000;
        private const int PollHiddenMs = 20000;

        private static readonly Dictionary<string, WpfBrush> _brushCache = new Dictionary<string, WpfBrush>(StringComparer.OrdinalIgnoreCase);
        private static readonly object _brushLock = new object();
        private static ControlTemplate _dialogCloseBtnTemplate;
        private static CubicEase _cubicEaseOut;

        private ControlTemplate _switchTemplate;
        private ControlTemplate _flatBtnTemplate;
        private ControlTemplate _tabBtnTemplate;
        private ControlTemplate _iconBtnTemplate;

        private Border _rootCard;
        private TranslateTransform _rootTranslate;
        private GradientStop _auroraStop0;
        private GradientStop _auroraStop1;
        private WpfPath _titleShield;

        private Grid _tabGrid;
        private Border _tabIndicator;
        private TranslateTransform _tabIndicatorTranslate;
        private WpfButton _tabHomeBtn;
        private TextBlock _tabHomeText;
        private WpfButton _tabAppsBtn;
        private TextBlock _tabAppsText;
        private WpfButton _tabSettingsBtn;
        private TextBlock _tabSettingsText;
        private UIElement _tabHomePanel;
        private UIElement _tabAppsPanel;
        private UIElement _tabSettingsPanel;
        private TranslateTransform _tabHomeTranslate;
        private TranslateTransform _tabAppsTranslate;
        private TranslateTransform _tabSettingsTranslate;
        private int _activeTabIndex;

        private Ellipse _heroStatusDot;
        private SolidColorBrush _heroStatusDotBrush;
        private Border _pingPill;
        private Border _sliderTrack;
        private SolidColorBrush _sliderTrackBgBrush;
        private SolidColorBrush _sliderTrackBorderBrush;
        private Border _sliderThumb;
        private SolidColorBrush _sliderThumbBgBrush;
        private TranslateTransform _sliderThumbTranslate;
        private TextBlock _sliderActionText;
        private string _sliderVisualMode = "off";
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
        private System.Windows.Controls.ProgressBar _updateProgressBar;

        private Border _gamesBadge;
        private TextBlock _gamesBadgeText;
        private TextBlock _appsCountText;
        private WpfButton _rescanBrowsersBtn;
        private WpfButton _addAppBtn;
        private StackPanel _appsListStack;
        private TextBlock _diagText;

        private WpfButton _profileBtn;
        private TextBlock _profileBtnText;
        private WpfButton _domainsBtn;
        private TextBlock _domainsBtnText;
        private WpfCheckBox _swBypassRu;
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
        private WinForms.ToolStripMenuItem _trayBypassRuItem;
        private Dictionary<string, WinForms.ToolStripMenuItem> _trayChannelItems = new Dictionary<string, WinForms.ToolStripMenuItem>();
        private Dictionary<string, int> _profilePings = new Dictionary<string, int>();
        private volatile bool _probingProfiles;
        private System.Drawing.Icon _icoOn;
        private System.Drawing.Icon _icoOff;
        private System.Drawing.Icon _icoWarn;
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
        private volatile bool _bypassRuInFlight;
        private volatile bool _pollInFlight;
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

        public static WpfBrush CreateFrozenTopSheenBrush()
        {
            string key = "sheen:top";
            lock (_brushLock)
            {
                WpfBrush cached;
                if (_brushCache.TryGetValue(key, out cached))
                {
                    return cached;
                }
                LinearGradientBrush sheen = new LinearGradientBrush();
                sheen.StartPoint = new System.Windows.Point(0.0, 0.5);
                sheen.EndPoint = new System.Windows.Point(1.0, 0.5);
                sheen.GradientStops.Add(new GradientStop(ColorFromHex("#00FFFFFF"), 0.0));
                sheen.GradientStops.Add(new GradientStop(ColorFromHex("#36FFFFFF"), 0.5));
                sheen.GradientStops.Add(new GradientStop(ColorFromHex("#00FFFFFF"), 1.0));
                sheen.Freeze();
                _brushCache[key] = sheen;
                return sheen;
            }
        }

        public static Border CreateGlassCardBorder(double cornerRadius, Thickness padding)
        {
            Border card = new Border();
            card.Background = CreateFrozenVerticalGradient("#172238", "#101829");
            card.BorderBrush = BrushFromHex("#243452");
            card.BorderThickness = new Thickness(1);
            card.CornerRadius = new CornerRadius(cornerRadius);
            card.Padding = padding;
            card.SnapsToDevicePixels = true;
            return card;
        }

        public static Border CreateNordicDialogCard(out StackPanel contentHost)
        {
            Border card = new Border();
            card.Background = CreateFrozenVerticalGradient("#0E1320", "#090D16");
            card.BorderBrush = BrushFromHex("#2A3752");
            card.BorderThickness = new Thickness(1);
            card.CornerRadius = new CornerRadius(18);
            card.ClipToBounds = true;
            card.SnapsToDevicePixels = true;

            Grid overlay = new Grid();
            Border topSheen = new Border();
            topSheen.Height = 1;
            topSheen.VerticalAlignment = VerticalAlignment.Top;
            topSheen.Margin = new Thickness(16, 0, 16, 0);
            topSheen.Background = CreateFrozenTopSheenBrush();
            topSheen.IsHitTestVisible = false;

            contentHost = new StackPanel();
            overlay.Children.Add(topSheen);
            overlay.Children.Add(contentHost);
            card.Child = overlay;
            return card;
        }

        public static WpfButton CreateDialogCloseButton()
        {
            if (_dialogCloseBtnTemplate == null)
            {
                string xaml =
                    "<ControlTemplate xmlns=\"http://schemas.microsoft.com/winfx/2006/xaml/presentation\" xmlns:x=\"http://schemas.microsoft.com/winfx/2006/xaml\" TargetType=\"Button\">" +
                    "<Border x:Name=\"bd\" CornerRadius=\"8\" Background=\"Transparent\" Width=\"26\" Height=\"26\" SnapsToDevicePixels=\"True\">" +
                    "<ContentPresenter HorizontalAlignment=\"Center\" VerticalAlignment=\"Center\"/>" +
                    "</Border>" +
                    "<ControlTemplate.Triggers>" +
                    "<Trigger Property=\"IsMouseOver\" Value=\"True\"><Setter TargetName=\"bd\" Property=\"Background\" Value=\"#24324D\"/></Trigger>" +
                    "<Trigger Property=\"IsPressed\" Value=\"True\"><Setter TargetName=\"bd\" Property=\"Background\" Value=\"#304163\"/></Trigger>" +
                    "</ControlTemplate.Triggers></ControlTemplate>";
                _dialogCloseBtnTemplate = (ControlTemplate)XamlReader.Parse(xaml);
            }
            WpfButton xBtn = new WpfButton();
            xBtn.Template = _dialogCloseBtnTemplate;
            xBtn.Content = new TextBlock { Text = "\u2715", Foreground = BrushFromHex("#94A3B8"), FontSize = 11.5 };
            xBtn.Cursor = System.Windows.Input.Cursors.Hand;
            return xBtn;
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
                string verPath = File.Exists(VersionFilePath)
                    ? VersionFilePath
                    : System.IO.Path.Combine(AppDomain.CurrentDomain.BaseDirectory, "version.txt");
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
            this.Title = "UnityMesh VPN";
            this.Width = 390;
            this.Height = 560;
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
                    this.Icon = System.Windows.Media.Imaging.BitmapFrame.Create(new Uri(AppIcoPath, UriKind.Absolute));
                }
            }
            catch { }

            this.Closing += MainWindow_Closing;
            this.StateChanged += MainWindow_StateChanged;
            this.IsVisibleChanged += MainWindow_IsVisibleChanged;

            string heroSliderBtnXaml =
                "<ControlTemplate xmlns=\"http://schemas.microsoft.com/winfx/2006/xaml/presentation\" xmlns:x=\"http://schemas.microsoft.com/winfx/2006/xaml\" TargetType=\"Button\">" +
                "<Border x:Name=\"bd\" Background=\"Transparent\" RenderTransformOrigin=\"0.5,0.5\" SnapsToDevicePixels=\"True\">" +
                "<Border.RenderTransform><ScaleTransform x:Name=\"bdScale\" ScaleX=\"1\" ScaleY=\"1\"/></Border.RenderTransform>" +
                "<ContentPresenter HorizontalAlignment=\"Stretch\" VerticalAlignment=\"Stretch\"/>" +
                "</Border>" +
                "<ControlTemplate.Triggers>" +
                "<Trigger Property=\"IsMouseOver\" Value=\"True\"><Setter TargetName=\"bd\" Property=\"Opacity\" Value=\"0.96\"/></Trigger>" +
                "<Trigger Property=\"IsPressed\" Value=\"True\">" +
                "<Trigger.EnterActions><BeginStoryboard><Storyboard>" +
                "<DoubleAnimation Storyboard.TargetName=\"bdScale\" Storyboard.TargetProperty=\"ScaleX\" To=\"0.985\" Duration=\"0:0:0.08\"/>" +
                "<DoubleAnimation Storyboard.TargetName=\"bdScale\" Storyboard.TargetProperty=\"ScaleY\" To=\"0.985\" Duration=\"0:0:0.08\"/>" +
                "</Storyboard></BeginStoryboard></Trigger.EnterActions>" +
                "<Trigger.ExitActions><BeginStoryboard><Storyboard>" +
                "<DoubleAnimation Storyboard.TargetName=\"bdScale\" Storyboard.TargetProperty=\"ScaleX\" To=\"1.0\" Duration=\"0:0:0.14\"/>" +
                "<DoubleAnimation Storyboard.TargetName=\"bdScale\" Storyboard.TargetProperty=\"ScaleY\" To=\"1.0\" Duration=\"0:0:0.14\"/>" +
                "</Storyboard></BeginStoryboard></Trigger.ExitActions>" +
                "</Trigger>" +
                "<Trigger Property=\"IsEnabled\" Value=\"False\"><Setter TargetName=\"bd\" Property=\"Opacity\" Value=\"0.78\"/></Trigger>" +
                "</ControlTemplate.Triggers></ControlTemplate>";
            ControlTemplate heroSliderBtnTemplate = (ControlTemplate)XamlReader.Parse(heroSliderBtnXaml);

            string flatBtnXaml =
                "<ControlTemplate xmlns=\"http://schemas.microsoft.com/winfx/2006/xaml/presentation\" xmlns:x=\"http://schemas.microsoft.com/winfx/2006/xaml\" TargetType=\"Button\">" +
                "<Border x:Name=\"bd\" CornerRadius=\"11\" Background=\"{TemplateBinding Background}\" BorderBrush=\"{TemplateBinding BorderBrush}\" BorderThickness=\"{TemplateBinding BorderThickness}\" Padding=\"{TemplateBinding Padding}\" RenderTransformOrigin=\"0.5,0.5\" SnapsToDevicePixels=\"True\" ClipToBounds=\"True\">" +
                "<Border.RenderTransform><ScaleTransform x:Name=\"bdScale\" ScaleX=\"1\" ScaleY=\"1\"/></Border.RenderTransform>" +
                "<Grid>" +
                "<Border x:Name=\"hoverMask\" Background=\"#14FFFFFF\" CornerRadius=\"10\" Opacity=\"0\" Margin=\"-8,-6\" IsHitTestVisible=\"False\"/>" +
                "<ContentPresenter HorizontalAlignment=\"Center\" VerticalAlignment=\"Center\"/>" +
                "</Grid>" +
                "</Border>" +
                "<ControlTemplate.Triggers>" +
                "<Trigger Property=\"IsMouseOver\" Value=\"True\">" +
                "<Trigger.EnterActions><BeginStoryboard><Storyboard><DoubleAnimation Storyboard.TargetName=\"hoverMask\" Storyboard.TargetProperty=\"Opacity\" To=\"1\" Duration=\"0:0:0.13\"/></Storyboard></BeginStoryboard></Trigger.EnterActions>" +
                "<Trigger.ExitActions><BeginStoryboard><Storyboard><DoubleAnimation Storyboard.TargetName=\"hoverMask\" Storyboard.TargetProperty=\"Opacity\" To=\"0\" Duration=\"0:0:0.14\"/></Storyboard></BeginStoryboard></Trigger.ExitActions>" +
                "</Trigger>" +
                "<Trigger Property=\"IsPressed\" Value=\"True\">" +
                "<Trigger.EnterActions><BeginStoryboard><Storyboard>" +
                "<DoubleAnimation Storyboard.TargetName=\"bdScale\" Storyboard.TargetProperty=\"ScaleX\" To=\"0.975\" Duration=\"0:0:0.08\"/>" +
                "<DoubleAnimation Storyboard.TargetName=\"bdScale\" Storyboard.TargetProperty=\"ScaleY\" To=\"0.975\" Duration=\"0:0:0.08\"/>" +
                "</Storyboard></BeginStoryboard></Trigger.EnterActions>" +
                "<Trigger.ExitActions><BeginStoryboard><Storyboard>" +
                "<DoubleAnimation Storyboard.TargetName=\"bdScale\" Storyboard.TargetProperty=\"ScaleX\" To=\"1.0\" Duration=\"0:0:0.14\"/>" +
                "<DoubleAnimation Storyboard.TargetName=\"bdScale\" Storyboard.TargetProperty=\"ScaleY\" To=\"1.0\" Duration=\"0:0:0.14\"/>" +
                "</Storyboard></BeginStoryboard></Trigger.ExitActions>" +
                "</Trigger>" +
                "<Trigger Property=\"IsEnabled\" Value=\"False\"><Setter TargetName=\"bd\" Property=\"Opacity\" Value=\"0.45\"/></Trigger>" +
                "</ControlTemplate.Triggers></ControlTemplate>";
            _flatBtnTemplate = (ControlTemplate)XamlReader.Parse(flatBtnXaml);

            string tabBtnXaml =
                "<ControlTemplate xmlns=\"http://schemas.microsoft.com/winfx/2006/xaml/presentation\" xmlns:x=\"http://schemas.microsoft.com/winfx/2006/xaml\" TargetType=\"Button\">" +
                "<Border x:Name=\"bd\" CornerRadius=\"10\" Background=\"Transparent\" Padding=\"{TemplateBinding Padding}\" SnapsToDevicePixels=\"True\">" +
                "<ContentPresenter HorizontalAlignment=\"Center\" VerticalAlignment=\"Center\"/>" +
                "</Border>" +
                "<ControlTemplate.Triggers>" +
                "<Trigger Property=\"IsMouseOver\" Value=\"True\"><Setter TargetName=\"bd\" Property=\"Background\" Value=\"#10FFFFFF\"/></Trigger>" +
                "<Trigger Property=\"IsPressed\" Value=\"True\"><Setter TargetName=\"bd\" Property=\"Background\" Value=\"#18FFFFFF\"/></Trigger>" +
                "</ControlTemplate.Triggers></ControlTemplate>";
            _tabBtnTemplate = (ControlTemplate)XamlReader.Parse(tabBtnXaml);

            string iconBtnXaml =
                "<ControlTemplate xmlns=\"http://schemas.microsoft.com/winfx/2006/xaml/presentation\" xmlns:x=\"http://schemas.microsoft.com/winfx/2006/xaml\" TargetType=\"Button\">" +
                "<Border x:Name=\"bd\" CornerRadius=\"8\" Background=\"Transparent\" Width=\"26\" Height=\"26\" SnapsToDevicePixels=\"True\">" +
                "<ContentPresenter HorizontalAlignment=\"Center\" VerticalAlignment=\"Center\"/>" +
                "</Border>" +
                "<ControlTemplate.Triggers>" +
                "<Trigger Property=\"IsMouseOver\" Value=\"True\"><Setter TargetName=\"bd\" Property=\"Background\" Value=\"#24324D\"/></Trigger>" +
                "<Trigger Property=\"IsPressed\" Value=\"True\"><Setter TargetName=\"bd\" Property=\"Background\" Value=\"#304163\"/></Trigger>" +
                "<Trigger Property=\"IsEnabled\" Value=\"False\"><Setter TargetName=\"bd\" Property=\"Opacity\" Value=\"0.4\"/></Trigger>" +
                "</ControlTemplate.Triggers></ControlTemplate>";
            _iconBtnTemplate = (ControlTemplate)XamlReader.Parse(iconBtnXaml);

            string titleBtnXaml =
                "<ControlTemplate xmlns=\"http://schemas.microsoft.com/winfx/2006/xaml/presentation\" xmlns:x=\"http://schemas.microsoft.com/winfx/2006/xaml\" TargetType=\"Button\">" +
                "<Border x:Name=\"bd\" CornerRadius=\"9\" Background=\"Transparent\" Width=\"28\" Height=\"24\" SnapsToDevicePixels=\"True\">" +
                "<ContentPresenter HorizontalAlignment=\"Center\" VerticalAlignment=\"Center\"/>" +
                "</Border>" +
                "<ControlTemplate.Triggers>" +
                "<Trigger Property=\"IsMouseOver\" Value=\"True\"><Setter TargetName=\"bd\" Property=\"Background\" Value=\"#22304A\"/></Trigger>" +
                "<Trigger Property=\"IsPressed\" Value=\"True\"><Setter TargetName=\"bd\" Property=\"Background\" Value=\"#2F4063\"/></Trigger>" +
                "</ControlTemplate.Triggers></ControlTemplate>";
            ControlTemplate titleBtnTemplate = (ControlTemplate)XamlReader.Parse(titleBtnXaml);

            string switchXaml =
                "<ControlTemplate xmlns=\"http://schemas.microsoft.com/winfx/2006/xaml/presentation\" xmlns:x=\"http://schemas.microsoft.com/winfx/2006/xaml\" TargetType=\"CheckBox\">" +
                "<Border x:Name=\"track\" Width=\"42\" Height=\"22\" CornerRadius=\"11\" BorderThickness=\"1\" Cursor=\"Hand\" SnapsToDevicePixels=\"True\">" +
                "<Border.Background><SolidColorBrush x:Name=\"trackBg\" Color=\"#243047\"/></Border.Background>" +
                "<Border.BorderBrush><SolidColorBrush x:Name=\"trackBd\" Color=\"#374766\"/></Border.BorderBrush>" +
                "<Ellipse x:Name=\"thumb\" Width=\"16\" Height=\"16\" Fill=\"#F8FAFC\" HorizontalAlignment=\"Left\" Margin=\"2,0,2,0\">" +
                "<Ellipse.RenderTransform><TranslateTransform x:Name=\"thumbTx\" X=\"0\"/></Ellipse.RenderTransform>" +
                "</Ellipse>" +
                "</Border>" +
                "<ControlTemplate.Triggers>" +
                "<Trigger Property=\"IsChecked\" Value=\"True\">" +
                "<Trigger.EnterActions><BeginStoryboard><Storyboard>" +
                "<DoubleAnimation Storyboard.TargetName=\"thumbTx\" Storyboard.TargetProperty=\"X\" To=\"20\" Duration=\"0:0:0.16\"><DoubleAnimation.EasingFunction><CubicEase EasingMode=\"EaseOut\"/></DoubleAnimation.EasingFunction></DoubleAnimation>" +
                "<ColorAnimation Storyboard.TargetName=\"trackBg\" Storyboard.TargetProperty=\"Color\" To=\"#10B981\" Duration=\"0:0:0.16\"/>" +
                "<ColorAnimation Storyboard.TargetName=\"trackBd\" Storyboard.TargetProperty=\"Color\" To=\"#34D399\" Duration=\"0:0:0.16\"/>" +
                "</Storyboard></BeginStoryboard></Trigger.EnterActions>" +
                "<Trigger.ExitActions><BeginStoryboard><Storyboard>" +
                "<DoubleAnimation Storyboard.TargetName=\"thumbTx\" Storyboard.TargetProperty=\"X\" To=\"0\" Duration=\"0:0:0.16\"><DoubleAnimation.EasingFunction><CubicEase EasingMode=\"EaseOut\"/></DoubleAnimation.EasingFunction></DoubleAnimation>" +
                "<ColorAnimation Storyboard.TargetName=\"trackBg\" Storyboard.TargetProperty=\"Color\" To=\"#243047\" Duration=\"0:0:0.16\"/>" +
                "<ColorAnimation Storyboard.TargetName=\"trackBd\" Storyboard.TargetProperty=\"Color\" To=\"#374766\" Duration=\"0:0:0.16\"/>" +
                "</Storyboard></BeginStoryboard></Trigger.ExitActions>" +
                "</Trigger>" +
                "<Trigger Property=\"IsEnabled\" Value=\"False\"><Setter TargetName=\"track\" Property=\"Opacity\" Value=\"0.45\"/></Trigger>" +
                "</ControlTemplate.Triggers></ControlTemplate>";
            _switchTemplate = (ControlTemplate)XamlReader.Parse(switchXaml);

            Border outerMargin = new Border();
            outerMargin.Padding = new Thickness(4);
            outerMargin.Background = WpfBrushes.Transparent;

            _rootTranslate = new TranslateTransform(0, 0);
            _rootCard = new Border();
            _rootCard.Background = CreateFrozenVerticalGradient("#0E1320", "#090D16");
            _rootCard.BorderBrush = BrushFromHex("#2A3752");
            _rootCard.BorderThickness = new Thickness(1);
            _rootCard.CornerRadius = new CornerRadius(22);
            _rootCard.ClipToBounds = true;
            _rootCard.SnapsToDevicePixels = true;
            _rootCard.RenderTransform = _rootTranslate;

            Grid rootSurfaceGrid = new Grid();

            // Ambient Nordic Aurora backdrop (top radial glow)
            _auroraStop0 = new GradientStop(ColorFromHex("#2464748B"), 0.0);
            _auroraStop1 = new GradientStop(ColorFromHex("#0A334155"), 0.55);
            RadialGradientBrush auroraBrush = new RadialGradientBrush();
            auroraBrush.Center = new System.Windows.Point(0.5, -0.05);
            auroraBrush.GradientOrigin = new System.Windows.Point(0.5, -0.05);
            auroraBrush.RadiusX = 0.85;
            auroraBrush.RadiusY = 0.85;
            auroraBrush.GradientStops.Add(_auroraStop0);
            auroraBrush.GradientStops.Add(_auroraStop1);
            auroraBrush.GradientStops.Add(new GradientStop(ColorFromHex("#000E1320"), 1.0));

            Border auroraLayer = new Border();
            auroraLayer.Height = 175;
            auroraLayer.VerticalAlignment = VerticalAlignment.Top;
            auroraLayer.IsHitTestVisible = false;
            auroraLayer.Background = auroraBrush;
            rootSurfaceGrid.Children.Add(auroraLayer);

            // Top 1px specular glass sheen
            Border topSheen = new Border();
            topSheen.Height = 1;
            topSheen.VerticalAlignment = VerticalAlignment.Top;
            topSheen.Margin = new Thickness(18, 0, 18, 0);
            topSheen.Background = CreateFrozenTopSheenBrush();
            topSheen.IsHitTestVisible = false;
            rootSurfaceGrid.Children.Add(topSheen);

            Grid rootGrid = new Grid();
            rootGrid.Margin = new Thickness(14, 10, 14, 10);
            rootGrid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto }); // 0: Title bar
            rootGrid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto }); // 1: Tab bar
            rootGrid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto }); // 2: Top banners
            rootGrid.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) }); // 3: Tab content
            rootGrid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto }); // 4: Shared footer

            // 1. Minimal Title Bar
            Grid titleBar = new Grid();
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

            _titleShield = new WpfPath();
            _titleShield.Data = Geometry.Parse("M 9,1 L 16,4 L 16,9.5 C 16,13.8 13,16.8 9,18 C 5,16.8 2,13.8 2,9.5 L 2,4 Z");
            _titleShield.Fill = BrushFromHex("#64748B");
            _titleShield.Width = 15;
            _titleShield.Height = 16;
            _titleShield.Stretch = Stretch.Uniform;
            _titleShield.Margin = new Thickness(0, 0, 7, 0);

            TextBlock titleText = new TextBlock();
            titleText.Text = "UnityMesh";
            titleText.Foreground = BrushFromHex("#F8FAFC");
            titleText.FontSize = 14;
            titleText.FontWeight = FontWeights.SemiBold;
            titleText.VerticalAlignment = VerticalAlignment.Center;

            titleLeft.Children.Add(_titleShield);
            titleLeft.Children.Add(titleText);

            _verBadge = new Border();
            _verBadge.Background = BrushFromHex("#14253E");
            _verBadge.BorderBrush = BrushFromHex("#284770");
            _verBadge.BorderThickness = new Thickness(1);
            _verBadge.CornerRadius = new CornerRadius(9);
            _verBadge.Padding = new Thickness(7, 1.5, 7, 1.5);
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
            _verBadgeText.Foreground = BrushFromHex("#38BDF8");
            _verBadgeText.FontSize = 10;
            _verBadgeText.FontWeight = FontWeights.SemiBold;
            _verBadge.Child = _verBadgeText;
            titleLeft.Children.Add(_verBadge);

            Grid.SetColumn(titleLeft, 0);

            StackPanel winBtns = new StackPanel();
            winBtns.Orientation = WpfOrientation.Horizontal;

            WpfButton minBtn = new WpfButton();
            minBtn.Template = titleBtnTemplate;
            minBtn.Content = new TextBlock { Text = "\u2014", Foreground = BrushFromHex("#94A3B8"), FontSize = 11.5 };
            minBtn.ToolTip = "Свернуть";
            minBtn.Cursor = System.Windows.Input.Cursors.Hand;
            minBtn.Click += delegate { this.WindowState = WindowState.Minimized; };

            WpfButton closeBtn = new WpfButton();
            closeBtn.Template = titleBtnTemplate;
            closeBtn.Content = new TextBlock { Text = "\u2715", Foreground = BrushFromHex("#94A3B8"), FontSize = 11.5 };
            closeBtn.ToolTip = "Закрыть";
            closeBtn.Cursor = System.Windows.Input.Cursors.Hand;
            closeBtn.Margin = new Thickness(3, 0, 0, 0);
            closeBtn.Click += delegate { this.Close(); };

            winBtns.Children.Add(minBtn);
            winBtns.Children.Add(closeBtn);
            Grid.SetColumn(winBtns, 1);

            titleBar.Children.Add(titleLeft);
            titleBar.Children.Add(winBtns);
            Grid.SetRow(titleBar, 0);
            rootGrid.Children.Add(titleBar);

            // 2. Pill Segmented Tab Bar with Sliding Indicator
            Border tabBarBorder = new Border();
            tabBarBorder.Background = BrushFromHex("#CC0F1727");
            tabBarBorder.BorderBrush = BrushFromHex("#212E48");
            tabBarBorder.BorderThickness = new Thickness(1);
            tabBarBorder.CornerRadius = new CornerRadius(13);
            tabBarBorder.Padding = new Thickness(3);
            tabBarBorder.Margin = new Thickness(0, 9, 0, 8);

            _tabGrid = new Grid();
            _tabGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1.0, GridUnitType.Star) });
            _tabGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(3) });
            _tabGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1.22, GridUnitType.Star) });
            _tabGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(3) });
            _tabGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1.0, GridUnitType.Star) });

            _tabIndicatorTranslate = new TranslateTransform(0, 0);
            _tabIndicator = new Border();
            _tabIndicator.Background = BrushFromHex("#202E4A");
            _tabIndicator.BorderBrush = BrushFromHex("#3A517D");
            _tabIndicator.BorderThickness = new Thickness(1);
            _tabIndicator.CornerRadius = new CornerRadius(10);
            _tabIndicator.HorizontalAlignment = WpfHorizontalAlignment.Left;
            _tabIndicator.VerticalAlignment = VerticalAlignment.Stretch;
            _tabIndicator.Width = 96;
            _tabIndicator.IsHitTestVisible = false;
            _tabIndicator.RenderTransform = _tabIndicatorTranslate;
            Grid.SetColumn(_tabIndicator, 0);
            Grid.SetColumnSpan(_tabIndicator, 5);
            _tabGrid.Children.Add(_tabIndicator);

            _tabHomeText = new TextBlock { Text = "Главная", FontSize = 11.4 };
            _tabHomeBtn = CreateTabButton(_tabHomeText, 0);
            Grid.SetColumn(_tabHomeBtn, 0);

            _tabAppsText = new TextBlock { Text = "Программы", FontSize = 11.4 };
            _tabAppsBtn = CreateTabButton(_tabAppsText, 1);
            Grid.SetColumn(_tabAppsBtn, 2);

            _tabSettingsText = new TextBlock { Text = "Настройки", FontSize = 11.4 };
            _tabSettingsBtn = CreateTabButton(_tabSettingsText, 2);
            Grid.SetColumn(_tabSettingsBtn, 4);

            _tabGrid.Children.Add(_tabHomeBtn);
            _tabGrid.Children.Add(_tabAppsBtn);
            _tabGrid.Children.Add(_tabSettingsBtn);
            _tabGrid.SizeChanged += delegate { UpdateTabIndicator(_activeTabIndex, false); };

            tabBarBorder.Child = _tabGrid;
            Grid.SetRow(tabBarBorder, 1);
            rootGrid.Children.Add(tabBarBorder);

            // 3. Daemon Offline & Silent Update Banners
            _daemonBanner = new Border();
            _daemonBanner.Background = BrushFromHex("#2A1D12");
            _daemonBanner.BorderBrush = BrushFromHex("#B45309");
            _daemonBanner.BorderThickness = new Thickness(1);
            _daemonBanner.CornerRadius = new CornerRadius(12);
            _daemonBanner.Padding = new Thickness(10, 6, 10, 6);
            _daemonBanner.Margin = new Thickness(0, 0, 0, 7);
            _daemonBanner.Visibility = Visibility.Collapsed;

            Grid bannerGrid = new Grid();
            bannerGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            bannerGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

            TextBlock bannerMsg = new TextBlock();
            bannerMsg.Text = "Служба не запущена";
            bannerMsg.Foreground = BrushFromHex("#FCD34D");
            bannerMsg.FontSize = 11.5;
            bannerMsg.VerticalAlignment = VerticalAlignment.Center;
            Grid.SetColumn(bannerMsg, 0);

            _startSvcBtn = new WpfButton();
            _startSvcBtn.Template = _flatBtnTemplate;
            _startSvcBtn.Content = new TextBlock { Text = "Запустить (UAC)", Foreground = BrushFromHex("#FDE68A"), FontSize = 11, FontWeight = FontWeights.SemiBold };
            _startSvcBtn.Background = BrushFromHex("#45270E");
            _startSvcBtn.BorderBrush = BrushFromHex("#B45309");
            _startSvcBtn.BorderThickness = new Thickness(1);
            _startSvcBtn.Padding = new Thickness(9, 4, 9, 4);
            _startSvcBtn.Cursor = System.Windows.Input.Cursors.Hand;
            _startSvcBtn.Click += StartServiceBtn_Click;
            Grid.SetColumn(_startSvcBtn, 1);

            bannerGrid.Children.Add(bannerMsg);
            bannerGrid.Children.Add(_startSvcBtn);
            _daemonBanner.Child = bannerGrid;

            _updateProgressCard = new Border();
            _updateProgressCard.Background = BrushFromHex("#102238");
            _updateProgressCard.BorderBrush = BrushFromHex("#254A73");
            _updateProgressCard.BorderThickness = new Thickness(1);
            _updateProgressCard.CornerRadius = new CornerRadius(12);
            _updateProgressCard.Padding = new Thickness(10, 7, 10, 7);
            _updateProgressCard.Margin = new Thickness(0, 0, 0, 7);
            _updateProgressCard.Visibility = Visibility.Collapsed;

            StackPanel updProgStack = new StackPanel();
            _updateProgressText = new TextBlock();
            _updateProgressText.Text = "Обновление...";
            _updateProgressText.Foreground = BrushFromHex("#BAE6FD");
            _updateProgressText.FontSize = 11;
            _updateProgressText.FontWeight = FontWeights.Medium;
            _updateProgressText.TextTrimming = TextTrimming.CharacterEllipsis;
            updProgStack.Children.Add(_updateProgressText);

            string progBarXaml =
                "<ControlTemplate xmlns=\"http://schemas.microsoft.com/winfx/2006/xaml/presentation\" xmlns:x=\"http://schemas.microsoft.com/winfx/2006/xaml\" TargetType=\"ProgressBar\">" +
                "<Border x:Name=\"PART_Track\" CornerRadius=\"3\" Background=\"{TemplateBinding Background}\">" +
                "<Border x:Name=\"PART_Indicator\" CornerRadius=\"3\" HorizontalAlignment=\"Left\" Background=\"{TemplateBinding Foreground}\"/>" +
                "</Border></ControlTemplate>";
            LinearGradientBrush progFill = new LinearGradientBrush();
            progFill.StartPoint = new System.Windows.Point(0, 0.5);
            progFill.EndPoint = new System.Windows.Point(1, 0.5);
            progFill.GradientStops.Add(new GradientStop(ColorFromHex("#10B981"), 0.0));
            progFill.GradientStops.Add(new GradientStop(ColorFromHex("#38BDF8"), 1.0));
            progFill.Freeze();

            _updateProgressBar = new System.Windows.Controls.ProgressBar();
            _updateProgressBar.Template = (ControlTemplate)XamlReader.Parse(progBarXaml);
            _updateProgressBar.Height = 5;
            _updateProgressBar.Minimum = 0;
            _updateProgressBar.Maximum = 100;
            _updateProgressBar.Value = 0;
            _updateProgressBar.Margin = new Thickness(0, 6, 0, 0);
            _updateProgressBar.Background = BrushFromHex("#17243A");
            _updateProgressBar.Foreground = progFill;
            _updateProgressBar.BorderThickness = new Thickness(0);
            updProgStack.Children.Add(_updateProgressBar);
            _updateProgressCard.Child = updProgStack;

            StackPanel topBanners = new StackPanel();
            topBanners.Children.Add(_daemonBanner);
            topBanners.Children.Add(_updateProgressCard);
            Grid.SetRow(topBanners, 2);
            rootGrid.Children.Add(topBanners);

            // 4. Tab Host
            Grid tabHost = new Grid();
            Grid.SetRow(tabHost, 3);

            // --- TAB 0: HOME ---
            _tabHomeTranslate = new TranslateTransform(0, 0);
            Grid homeGrid = new Grid();
            homeGrid.RenderTransform = _tabHomeTranslate;
            homeGrid.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) }); // Hero Glass Card
            homeGrid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto }); // 3-col Metrics
            homeGrid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto }); // Quick Controls
            homeGrid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto }); // Primary Actions

            Border heroCard = new Border();
            heroCard.Background = CreateFrozenVerticalGradient("#1A263E", "#121B2E");
            heroCard.BorderBrush = BrushFromHex("#2A3B5E");
            heroCard.BorderThickness = new Thickness(1);
            heroCard.CornerRadius = new CornerRadius(18);
            heroCard.Padding = new Thickness(15, 14, 15, 14);
            heroCard.VerticalAlignment = VerticalAlignment.Center;
            heroCard.Margin = new Thickness(0, 2, 0, 8);
            heroCard.SnapsToDevicePixels = true;

            StackPanel heroStack = new StackPanel();

            // Hero Header: Status Dot + Title (left) | Live Ping Pill (right)
            Grid heroTop = new Grid();
            heroTop.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            heroTop.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

            StackPanel heroStatusRow = new StackPanel();
            heroStatusRow.Orientation = WpfOrientation.Horizontal;
            heroStatusRow.VerticalAlignment = VerticalAlignment.Center;

            _heroStatusDotBrush = new SolidColorBrush(ColorFromHex("#64748B"));
            _heroStatusDot = new Ellipse();
            _heroStatusDot.Width = 9;
            _heroStatusDot.Height = 9;
            _heroStatusDot.Fill = _heroStatusDotBrush;
            _heroStatusDot.Margin = new Thickness(0, 1, 8, 0);
            _heroStatusDot.VerticalAlignment = VerticalAlignment.Center;

            _statusTitle = new TextBlock();
            _statusTitle.Text = "Проверка...";
            _statusTitle.Foreground = BrushFromHex("#E2E8F0");
            _statusTitle.FontSize = 16.5;
            _statusTitle.FontWeight = FontWeights.SemiBold;
            _statusTitle.VerticalAlignment = VerticalAlignment.Center;

            heroStatusRow.Children.Add(_heroStatusDot);
            heroStatusRow.Children.Add(_statusTitle);
            Grid.SetColumn(heroStatusRow, 0);

            _pingPill = new Border();
            _pingPill.Background = BrushFromHex("#131D31");
            _pingPill.BorderBrush = BrushFromHex("#243554");
            _pingPill.BorderThickness = new Thickness(1);
            _pingPill.CornerRadius = new CornerRadius(10);
            _pingPill.Padding = new Thickness(9, 3, 9, 3);
            _pingPill.VerticalAlignment = VerticalAlignment.Center;

            _pingText = new TextBlock();
            _pingText.Text = "\u2014";
            _pingText.Foreground = BrushFromHex("#64748B");
            _pingText.FontSize = 11.2;
            _pingText.FontWeight = FontWeights.SemiBold;
            _pingPill.Child = _pingText;
            Grid.SetColumn(_pingPill, 1);

            heroTop.Children.Add(heroStatusRow);
            heroTop.Children.Add(_pingPill);
            heroStack.Children.Add(heroTop);

            _statusSub = new TextBlock();
            _statusSub.Text = "Подключение к локальному контроллеру";
            _statusSub.Foreground = BrushFromHex("#94A3B8");
            _statusSub.FontSize = 11.4;
            _statusSub.Margin = new Thickness(0, 6, 0, 16);
            _statusSub.TextTrimming = TextTrimming.CharacterEllipsis;
            heroStack.Children.Add(_statusSub);

            // Full-Width Tactile Pill Slider Toggle
            _sliderTrackBgBrush = new SolidColorBrush(ColorFromHex("#1A2234"));
            _sliderTrackBorderBrush = new SolidColorBrush(ColorFromHex("#334155"));
            _sliderThumbBgBrush = new SolidColorBrush(ColorFromHex("#24314A"));
            _sliderThumbTranslate = new TranslateTransform(0, 0);

            _powerButton = new WpfButton();
            _powerButton.Template = heroSliderBtnTemplate;
            _powerButton.Height = 48;
            _powerButton.HorizontalAlignment = WpfHorizontalAlignment.Stretch;
            _powerButton.Cursor = System.Windows.Input.Cursors.Hand;
            _powerButton.Click += PowerButton_Click;

            _sliderTrack = new Border();
            _sliderTrack.Height = 48;
            _sliderTrack.CornerRadius = new CornerRadius(24);
            _sliderTrack.BorderThickness = new Thickness(1.5);
            _sliderTrack.Background = _sliderTrackBgBrush;
            _sliderTrack.BorderBrush = _sliderTrackBorderBrush;
            _sliderTrack.ClipToBounds = true;
            _sliderTrack.SnapsToDevicePixels = true;
            _sliderTrack.SizeChanged += delegate { SyncHeroSliderThumbPosition(false); };

            Grid sliderGrid = new Grid();

            _sliderActionText = new TextBlock();
            _sliderActionText.Text = "Проверка состояния...";
            _sliderActionText.Foreground = BrushFromHex("#CBD5E1");
            _sliderActionText.FontSize = 12.2;
            _sliderActionText.FontWeight = FontWeights.SemiBold;
            _sliderActionText.HorizontalAlignment = WpfHorizontalAlignment.Center;
            _sliderActionText.VerticalAlignment = VerticalAlignment.Center;
            _sliderActionText.Margin = new Thickness(48, 0, 48, 0);
            _sliderActionText.TextTrimming = TextTrimming.CharacterEllipsis;
            _sliderActionText.IsHitTestVisible = false;

            _sliderThumb = new Border();
            _sliderThumb.Width = 40;
            _sliderThumb.Height = 40;
            _sliderThumb.CornerRadius = new CornerRadius(20);
            _sliderThumb.Background = _sliderThumbBgBrush;
            _sliderThumb.HorizontalAlignment = WpfHorizontalAlignment.Left;
            _sliderThumb.VerticalAlignment = VerticalAlignment.Center;
            _sliderThumb.Margin = new Thickness(4, 0, 4, 0);
            _sliderThumb.RenderTransform = _sliderThumbTranslate;
            _sliderThumb.SnapsToDevicePixels = true;

            Viewbox iconBox = new Viewbox();
            iconBox.Width = 18;
            iconBox.Height = 18;
            iconBox.HorizontalAlignment = WpfHorizontalAlignment.Center;
            iconBox.VerticalAlignment = VerticalAlignment.Center;

            Canvas powerCanvas = new Canvas();
            powerCanvas.Width = 40;
            powerCanvas.Height = 40;
            _powerIconPath = new WpfPath();
            Geometry powerGeom = Geometry.Parse("M 26.3,11.1 A 11,11 0 1 1 13.7,11.1 M 20,5.5 L 20,17.5");
            powerGeom.Freeze();
            _powerIconPath.Data = powerGeom;
            _powerIconPath.Stroke = BrushFromHex("#94A3B8");
            _powerIconPath.StrokeThickness = 3.4;
            _powerIconPath.StrokeStartLineCap = PenLineCap.Round;
            _powerIconPath.StrokeEndLineCap = PenLineCap.Round;
            powerCanvas.Children.Add(_powerIconPath);
            iconBox.Child = powerCanvas;
            _sliderThumb.Child = iconBox;

            sliderGrid.Children.Add(_sliderActionText);
            sliderGrid.Children.Add(_sliderThumb);
            _sliderTrack.Child = sliderGrid;
            _powerButton.Content = _sliderTrack;

            heroStack.Children.Add(_powerButton);
            heroCard.Child = heroStack;
            Grid.SetRow(heroCard, 0);
            homeGrid.Children.Add(heroCard);

            // 3-Column Glass Telemetry Strip
            Grid metricGrid = new Grid();
            metricGrid.Margin = new Thickness(0, 0, 0, 8);
            metricGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            metricGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(7) });
            metricGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1.15, GridUnitType.Star) });
            metricGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(7) });
            metricGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });

            Border uptimeCard = CreateMetricCard("ВРЕМЯ", out _uptimeText);
            _uptimeText.Text = "\u2014";
            _uptimeText.Foreground = BrushFromHex("#E2E8F0");
            Grid.SetColumn(uptimeCard, 0);

            Border speedCard = CreateMetricCard("СКОРОСТЬ", out _trafficSpeedText);
            _trafficSpeedText.Text = "\u2193 0 Кбит/с\n\u2191 0 Кбит/с";
            _trafficSpeedText.Foreground = BrushFromHex("#64748B");
            _trafficSpeedText.FontSize = 10.2;
            _trafficSpeedText.LineHeight = 13;
            _trafficSpeedText.LineStackingStrategy = LineStackingStrategy.BlockLineHeight;
            _trafficSpeedText.TextAlignment = TextAlignment.Center;
            _trafficSpeedText.Margin = new Thickness(0, 2, 0, 0);
            Grid.SetColumn(speedCard, 2);

            Border trafficCard = CreateMetricCard("ТРАФИК", out _trafficTotalText);
            _trafficTotalText.Text = "0 МБ";
            _trafficTotalText.Foreground = BrushFromHex("#CBD5E1");
            Grid.SetColumn(trafficCard, 4);

            metricGrid.Children.Add(uptimeCard);
            metricGrid.Children.Add(speedCard);
            metricGrid.Children.Add(trafficCard);
            Grid.SetRow(metricGrid, 1);
            homeGrid.Children.Add(metricGrid);

            // Quick Controls Glass Card
            Border quickCard = CreateGlassCardBorder(14, new Thickness(12, 3, 12, 3));
            quickCard.Margin = new Thickness(0, 0, 0, 8);

            StackPanel quickStack = new StackPanel();

            Grid gamesRow = new Grid();
            gamesRow.Margin = new Thickness(0, 6, 0, 6);
            gamesRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            gamesRow.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

            TextBlock gamesLbl = new TextBlock();
            gamesLbl.Text = "Игры напрямую";
            gamesLbl.Foreground = BrushFromHex("#CBD5E1");
            gamesLbl.FontSize = 11.8;
            gamesLbl.VerticalAlignment = VerticalAlignment.Center;
            gamesLbl.ToolTip = "Весь игровой UDP/TCP трафик (Fortnite, CS2, Roblox) идёт напрямую в обход VPN";
            Grid.SetColumn(gamesLbl, 0);

            _gamesBadge = new Border();
            _gamesBadge.Background = BrushFromHex("#192338");
            _gamesBadge.CornerRadius = new CornerRadius(8);
            _gamesBadge.Padding = new Thickness(8, 2.5, 8, 2.5);
            _gamesBadge.VerticalAlignment = VerticalAlignment.Center;
            _gamesBadgeText = new TextBlock();
            _gamesBadgeText.Text = "...";
            _gamesBadgeText.Foreground = BrushFromHex("#94A3B8");
            _gamesBadgeText.FontSize = 10.4;
            _gamesBadgeText.FontWeight = FontWeights.SemiBold;
            _gamesBadge.Child = _gamesBadgeText;
            Grid.SetColumn(_gamesBadge, 1);

            gamesRow.Children.Add(gamesLbl);
            gamesRow.Children.Add(_gamesBadge);
            quickStack.Children.Add(gamesRow);

            Border quickDiv = new Border();
            quickDiv.Height = 1;
            quickDiv.Background = BrushFromHex("#18FFFFFF");
            quickStack.Children.Add(quickDiv);

            Grid bypassRow = new Grid();
            bypassRow.Margin = new Thickness(0, 6, 0, 6);
            bypassRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            bypassRow.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

            TextBlock bypassLbl = new TextBlock();
            bypassLbl.Text = "Сайты РФ напрямую";
            bypassLbl.Foreground = BrushFromHex("#E2E8F0");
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
            quickStack.Children.Add(bypassRow);

            quickCard.Child = quickStack;
            Grid.SetRow(quickCard, 2);
            homeGrid.Children.Add(quickCard);

            // Primary Action Row
            Grid actionGrid = new Grid();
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
            Grid.SetRow(actionGrid, 3);
            homeGrid.Children.Add(actionGrid);

            _tabHomePanel = homeGrid;
            tabHost.Children.Add(_tabHomePanel);

            // --- TAB 1: APPS ---
            _tabAppsTranslate = new TranslateTransform(0, 0);
            Grid appsPanel = new Grid();
            appsPanel.RenderTransform = _tabAppsTranslate;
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
            appsTitle.Foreground = BrushFromHex("#F1F5F9");
            appsTitle.FontSize = 12.6;
            appsTitle.FontWeight = FontWeights.SemiBold;
            appsTitle.VerticalAlignment = VerticalAlignment.Center;

            Border countPill = new Border();
            countPill.Background = BrushFromHex("#192338");
            countPill.BorderBrush = BrushFromHex("#283959");
            countPill.BorderThickness = new Thickness(1);
            countPill.CornerRadius = new CornerRadius(9);
            countPill.Padding = new Thickness(7, 1.5, 7, 1.5);
            countPill.Margin = new Thickness(7, 0, 0, 0);
            countPill.VerticalAlignment = VerticalAlignment.Center;
            _appsCountText = new TextBlock();
            _appsCountText.Text = "0";
            _appsCountText.Foreground = BrushFromHex("#94A3B8");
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
            _rescanBrowsersBtn.Content = new TextBlock { Text = "\u21BB Найти", Foreground = BrushFromHex("#CBD5E1"), FontSize = 11, FontWeight = FontWeights.Medium };
            _rescanBrowsersBtn.Background = BrushFromHex("#182236");
            _rescanBrowsersBtn.BorderBrush = BrushFromHex("#2B3B59");
            _rescanBrowsersBtn.BorderThickness = new Thickness(1);
            _rescanBrowsersBtn.Padding = new Thickness(9, 4.5, 9, 4.5);
            _rescanBrowsersBtn.Margin = new Thickness(0, 0, 6, 0);
            _rescanBrowsersBtn.ToolTip = "Найти установленные браузеры и программы (Discord, Serein, Spotify, Telegram) и скрыть удалённые";
            _rescanBrowsersBtn.Cursor = System.Windows.Input.Cursors.Hand;
            _rescanBrowsersBtn.Click += RescanBrowsersBtn_Click;

            _addAppBtn = new WpfButton();
            _addAppBtn.Template = _flatBtnTemplate;
            _addAppBtn.Content = new TextBlock { Text = "+ Добавить", Foreground = BrushFromHex("#7DD3FC"), FontSize = 11, FontWeight = FontWeights.SemiBold };
            _addAppBtn.Background = BrushFromHex("#132842");
            _addAppBtn.BorderBrush = BrushFromHex("#264B75");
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

            Border appsListCard = CreateGlassCardBorder(15, new Thickness(10, 6, 6, 6));

            string slimScrollXaml =
                "<Style xmlns=\"http://schemas.microsoft.com/winfx/2006/xaml/presentation\" xmlns:x=\"http://schemas.microsoft.com/winfx/2006/xaml\" TargetType=\"ScrollBar\">" +
                "<Setter Property=\"Width\" Value=\"5\"/>" +
                "<Setter Property=\"MinWidth\" Value=\"5\"/>" +
                "<Setter Property=\"Background\" Value=\"Transparent\"/>" +
                "<Setter Property=\"Template\">" +
                "<Setter.Value>" +
                "<ControlTemplate TargetType=\"ScrollBar\">" +
                "<Grid Background=\"Transparent\" SnapsToDevicePixels=\"True\">" +
                "<Track x:Name=\"PART_Track\" IsDirectionReversed=\"True\">" +
                "<Track.DecreaseRepeatButton><RepeatButton Command=\"ScrollBar.LineUpCommand\" Opacity=\"0\" Focusable=\"False\"/></Track.DecreaseRepeatButton>" +
                "<Track.IncreaseRepeatButton><RepeatButton Command=\"ScrollBar.LineDownCommand\" Opacity=\"0\" Focusable=\"False\"/></Track.IncreaseRepeatButton>" +
                "<Track.Thumb>" +
                "<Thumb>" +
                "<Thumb.Template>" +
                "<ControlTemplate TargetType=\"Thumb\">" +
                "<Border x:Name=\"tb\" CornerRadius=\"2.5\" Background=\"#2F4061\" Margin=\"0,2,0,2\"/>" +
                "<ControlTemplate.Triggers>" +
                "<Trigger Property=\"IsMouseOver\" Value=\"True\"><Setter TargetName=\"tb\" Property=\"Background\" Value=\"#475F8F\"/></Trigger>" +
                "<Trigger Property=\"IsDragging\" Value=\"True\"><Setter TargetName=\"tb\" Property=\"Background\" Value=\"#5E7CB5\"/></Trigger>" +
                "</ControlTemplate.Triggers></ControlTemplate>" +
                "</Thumb.Template>" +
                "</Thumb>" +
                "</Track.Thumb>" +
                "</Track>" +
                "</Grid>" +
                "</ControlTemplate>" +
                "</Setter.Value>" +
                "</Setter>" +
                "</Style>";

            ScrollViewer appsScroll = new ScrollViewer();
            appsScroll.VerticalScrollBarVisibility = ScrollBarVisibility.Auto;
            appsScroll.HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled;
            try
            {
                Style slimScrollStyle = (Style)XamlReader.Parse(slimScrollXaml);
                appsScroll.Resources.Add(typeof(ScrollBar), slimScrollStyle);
            }
            catch { }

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
            _tabSettingsTranslate = new TranslateTransform(0, 0);
            ScrollViewer settingsScroll = new ScrollViewer();
            settingsScroll.VerticalScrollBarVisibility = ScrollBarVisibility.Auto;
            settingsScroll.HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled;
            settingsScroll.RenderTransform = _tabSettingsTranslate;
            StackPanel settingsPanel = new StackPanel();
            settingsScroll.Content = settingsPanel;

            Border settingsCard = CreateGlassCardBorder(14, new Thickness(12, 2, 12, 2));

            StackPanel settingsStack = new StackPanel();

            // Row 1: Connection Profile
            Grid profRow = new Grid();
            profRow.Margin = new Thickness(0, 6, 0, 6);
            profRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            profRow.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

            StackPanel profTextCol = new StackPanel();
            profTextCol.VerticalAlignment = VerticalAlignment.Center;
            profTextCol.Margin = new Thickness(0, 0, 8, 0);
            TextBlock profTitle = new TextBlock();
            profTitle.Text = "Канал подключения";
            profTitle.Foreground = BrushFromHex("#E2E8F0");
            profTitle.FontSize = 11.8;
            profTitle.FontWeight = FontWeights.Medium;
            TextBlock profSub = new TextBlock();
            profSub.Text = "Авто или закреплённый режим";
            profSub.Foreground = BrushFromHex("#7D8CA6");
            profSub.FontSize = 10.1;
            profSub.Margin = new Thickness(0, 1, 0, 0);
            profTextCol.Children.Add(profTitle);
            profTextCol.Children.Add(profSub);
            Grid.SetColumn(profTextCol, 0);

            _profileBtnText = new TextBlock();
            _profileBtnText.Text = "Авто \u25BE";
            _profileBtnText.Foreground = BrushFromHex("#CBD5E1");
            _profileBtnText.FontSize = 11;
            _profileBtnText.FontWeight = FontWeights.SemiBold;

            _profileBtn = new WpfButton();
            _profileBtn.Template = _flatBtnTemplate;
            _profileBtn.Content = _profileBtnText;
            _profileBtn.Background = BrushFromHex("#192338");
            _profileBtn.BorderBrush = BrushFromHex("#2C3D5E");
            _profileBtn.BorderThickness = new Thickness(1);
            _profileBtn.Padding = new Thickness(10, 4.5, 10, 4.5);
            _profileBtn.VerticalAlignment = VerticalAlignment.Center;
            _profileBtn.Cursor = System.Windows.Input.Cursors.Hand;
            _profileBtn.Click += ProfileBtn_Click;
            Grid.SetColumn(_profileBtn, 1);

            profRow.Children.Add(profTextCol);
            profRow.Children.Add(_profileBtn);
            settingsStack.Children.Add(profRow);

            Border divDom = new Border();
            divDom.Height = 1;
            divDom.Background = BrushFromHex("#18FFFFFF");
            settingsStack.Children.Add(divDom);

            // Row 2: Domain Exceptions
            Grid domRow = new Grid();
            domRow.Margin = new Thickness(0, 6, 0, 6);
            domRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            domRow.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

            StackPanel domTextCol = new StackPanel();
            domTextCol.VerticalAlignment = VerticalAlignment.Center;
            domTextCol.Margin = new Thickness(0, 0, 8, 0);
            TextBlock domTitle = new TextBlock();
            domTitle.Text = "Исключения доменов";
            domTitle.Foreground = BrushFromHex("#E2E8F0");
            domTitle.FontSize = 11.8;
            domTitle.FontWeight = FontWeights.Medium;
            TextBlock domSub = new TextBlock();
            domSub.Text = "Свои сайты напрямую или через VPN";
            domSub.Foreground = BrushFromHex("#7D8CA6");
            domSub.FontSize = 10.1;
            domSub.Margin = new Thickness(0, 1, 0, 0);
            domTextCol.Children.Add(domTitle);
            domTextCol.Children.Add(domSub);
            Grid.SetColumn(domTextCol, 0);

            _domainsBtnText = new TextBlock();
            _domainsBtnText.Text = "Настроить";
            _domainsBtnText.Foreground = BrushFromHex("#CBD5E1");
            _domainsBtnText.FontSize = 11;
            _domainsBtnText.FontWeight = FontWeights.Medium;

            _domainsBtn = new WpfButton();
            _domainsBtn.Template = _flatBtnTemplate;
            _domainsBtn.Content = _domainsBtnText;
            _domainsBtn.Background = BrushFromHex("#192338");
            _domainsBtn.BorderBrush = BrushFromHex("#2C3D5E");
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

            // Row 3, 4 & 5: Autostart + Minimize to Tray + Global Hotkey
            _swAutostart = CreateSettingSwitchRow(settingsStack, "Автозагрузка с Windows", "Старт в трей и VPN при входе", _switchTemplate, true);
            _swMinToTray = CreateSettingSwitchRow(settingsStack, "Сворачивать в трей", "Оставлять иконку рядом с часами", _switchTemplate, true);
            _swHotkey = CreateSettingSwitchRow(settingsStack, "Горячая клавиша", "Ctrl+Alt+V \u2014 вкл/выкл VPN", _switchTemplate, true);

            settingsCard.Child = settingsStack;
            settingsPanel.Children.Add(settingsCard);

            // Tools Card (2x4)
            Border toolsCard = CreateGlassCardBorder(14, new Thickness(12, 8, 12, 8));
            toolsCard.Margin = new Thickness(0, 7, 0, 0);

            StackPanel toolsStack = new StackPanel();
            TextBlock toolsTitle = new TextBlock();
            toolsTitle.Text = "Инструменты";
            toolsTitle.Foreground = BrushFromHex("#7D8CA6");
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
            _copyProxyBtn.ToolTip = "Скопировать локальный HTTP (:10813) или SOCKS5 (:10808) прокси";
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
            _uninstallBtn.Background = BrushFromHex("#2B141A");
            _uninstallBtn.BorderBrush = BrushFromHex("#7F1D1D");
            TextBlock uninstTb = _uninstallBtn.Content as TextBlock;
            if (uninstTb != null) uninstTb.Foreground = BrushFromHex("#FCA5A5");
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
            settingsNote.Foreground = BrushFromHex("#E2E8F0");
            settingsNote.FontSize = 12;
            settingsNote.FontWeight = FontWeights.SemiBold;
            settingsNote.HorizontalAlignment = WpfHorizontalAlignment.Center;
            settingsNote.Margin = new Thickness(0, 8, 0, 0);
            settingsPanel.Children.Add(settingsNote);

            _tabSettingsPanel = settingsScroll;
            _tabSettingsPanel.Visibility = Visibility.Collapsed;
            tabHost.Children.Add(_tabSettingsPanel);

            rootGrid.Children.Add(tabHost);

            // 5. Shared Footer Status Line
            StackPanel footerStack = new StackPanel();
            Border footerDiv = new Border();
            footerDiv.Height = 1;
            footerDiv.Background = BrushFromHex("#18FFFFFF");
            footerDiv.Margin = new Thickness(0, 8, 0, 6);
            footerStack.Children.Add(footerDiv);

            _diagText = new TextBlock();
            _diagText.Text = "Готов к работе \u2022 Нажмите \u00abПроверить IP\u00bb для замера";
            _diagText.Foreground = BrushFromHex("#7D8CA6");
            _diagText.FontSize = 10.6;
            _diagText.TextTrimming = TextTrimming.CharacterEllipsis;
            footerStack.Children.Add(_diagText);

            Grid.SetRow(footerStack, 4);
            rootGrid.Children.Add(footerStack);

            _cachedRegAutostart = IsRegistryAutostartEnabled();
            _updatingUi = true;
            _swBypassRu.IsChecked = true;
            _swAutostart.IsChecked = _cachedRegAutostart;
            _swMinToTray.IsChecked = _minimizeToTray;
            _swHotkey.IsChecked = _hotkeyEnabled;
            _updatingUi = false;

            _swBypassRu.Checked += SwBypassRu_Changed;
            _swBypassRu.Unchecked += SwBypassRu_Changed;
            _swAutostart.Checked += SwAutostart_Changed;
            _swAutostart.Unchecked += SwAutostart_Changed;
            _swMinToTray.Checked += SwMinToTray_Changed;
            _swMinToTray.Unchecked += SwMinToTray_Changed;
            _swHotkey.Checked += SwHotkey_Changed;
            _swHotkey.Unchecked += SwHotkey_Changed;

            SelectTab(0);

            rootSurfaceGrid.Children.Add(rootGrid);
            _rootCard.Child = rootSurfaceGrid;
            outerMargin.Child = _rootCard;
            this.Content = outerMargin;
        }

        private WpfButton CreateTabButton(TextBlock label, int tabIdx)
        {
            WpfButton btn = new WpfButton();
            btn.Template = _tabBtnTemplate;
            btn.Content = label;
            btn.BorderThickness = new Thickness(0);
            btn.Padding = new Thickness(6, 6, 6, 6);
            btn.Cursor = System.Windows.Input.Cursors.Hand;
            int capturedIdx = tabIdx;
            btn.Click += delegate { SelectTab(capturedIdx); };
            return btn;
        }

        private void SelectTab(int idx)
        {
            if (idx < 0 || idx > 2) idx = 0;
            int prevIdx = _activeTabIndex;
            _activeTabIndex = idx;

            if (_tabHomePanel != null) _tabHomePanel.Visibility = (idx == 0) ? Visibility.Visible : Visibility.Collapsed;
            if (_tabAppsPanel != null) _tabAppsPanel.Visibility = (idx == 1) ? Visibility.Visible : Visibility.Collapsed;
            if (_tabSettingsPanel != null) _tabSettingsPanel.Visibility = (idx == 2) ? Visibility.Visible : Visibility.Collapsed;

            StyleTabText(_tabHomeText, idx == 0);
            StyleTabText(_tabAppsText, idx == 1);
            StyleTabText(_tabSettingsText, idx == 2);

            bool shouldAnimate = (prevIdx != idx) && IsWindowActivelyShown();
            UpdateTabIndicator(idx, shouldAnimate);

            UIElement activePanel = (idx == 0) ? _tabHomePanel : ((idx == 1) ? _tabAppsPanel : _tabSettingsPanel);
            TranslateTransform activeTx = (idx == 0) ? _tabHomeTranslate : ((idx == 1) ? _tabAppsTranslate : _tabSettingsTranslate);
            if (activePanel != null && activeTx != null)
            {
                if (shouldAnimate)
                {
                    double startX = (idx >= prevIdx) ? 12.0 : -12.0;
                    Duration dur = new Duration(TimeSpan.FromMilliseconds(180));
                    CubicEase ease = CreateCubicEase();

                    DoubleAnimation opAnim = new DoubleAnimation(0.55, 1.0, dur);
                    opAnim.EasingFunction = ease;
                    activePanel.BeginAnimation(UIElement.OpacityProperty, opAnim);

                    DoubleAnimation txAnim = new DoubleAnimation(startX, 0.0, dur);
                    txAnim.EasingFunction = ease;
                    activeTx.BeginAnimation(TranslateTransform.XProperty, txAnim);
                }
                else
                {
                    activePanel.BeginAnimation(UIElement.OpacityProperty, null);
                    activePanel.Opacity = 1.0;
                    activeTx.BeginAnimation(TranslateTransform.XProperty, null);
                    activeTx.X = 0.0;
                }
            }
        }

        private void UpdateTabIndicator(int idx, bool animate)
        {
            if (_tabIndicator == null || _tabIndicatorTranslate == null || _tabGrid == null) return;
            WpfButton targetBtn = (idx == 0) ? _tabHomeBtn : ((idx == 1) ? _tabAppsBtn : _tabSettingsBtn);
            if (targetBtn == null) return;

            double targetX = 0.0;
            double targetW = targetBtn.ActualWidth;
            if (targetW > 1.0 && _tabGrid.ActualWidth > 1.0)
            {
                try
                {
                    targetX = targetBtn.TranslatePoint(new System.Windows.Point(0, 0), _tabGrid).X;
                }
                catch { }
            }
            else
            {
                double approxW = (_tabGrid.ActualWidth > 20) ? ((_tabGrid.ActualWidth - 6) / 3.22) : 96.0;
                targetW = (idx == 1) ? (approxW * 1.22) : approxW;
                targetX = (idx == 0) ? 0.0 : ((idx == 1) ? (approxW + 3.0) : (approxW * 2.22 + 6.0));
            }

            if (animate && IsWindowActivelyShown())
            {
                Duration dur = new Duration(TimeSpan.FromMilliseconds(180));
                CubicEase ease = CreateCubicEase();
                double curW = double.IsNaN(_tabIndicator.Width) ? targetW : _tabIndicator.Width;

                DoubleAnimation xAnim = new DoubleAnimation(targetX, dur);
                xAnim.EasingFunction = ease;
                _tabIndicatorTranslate.BeginAnimation(TranslateTransform.XProperty, xAnim);

                DoubleAnimation wAnim = new DoubleAnimation(curW, targetW, dur);
                wAnim.EasingFunction = ease;
                _tabIndicator.BeginAnimation(FrameworkElement.WidthProperty, wAnim);
            }
            else
            {
                _tabIndicatorTranslate.BeginAnimation(TranslateTransform.XProperty, null);
                _tabIndicatorTranslate.X = targetX;
                _tabIndicator.BeginAnimation(FrameworkElement.WidthProperty, null);
                _tabIndicator.Width = targetW;
            }
        }

        private static void StyleTabText(TextBlock text, bool active)
        {
            if (text == null) return;
            text.Foreground = BrushFromHex(active ? "#F8FAFC" : "#8B9BB4");
            text.FontWeight = active ? FontWeights.SemiBold : FontWeights.Medium;
        }

        private void SyncHeroSliderThumbPosition(bool animate)
        {
            if (_sliderThumbTranslate == null) return;
            double w = (_sliderTrack != null && _sliderTrack.ActualWidth > 60) ? _sliderTrack.ActualWidth : 320.0;
            double maxX = Math.Max(0.0, w - 51.0);
            double targetX = (_sliderVisualMode == "on")
                ? maxX
                : ((_sliderVisualMode == "transition") ? (maxX * 0.5) : 0.0);

            if (animate && IsWindowActivelyShown())
            {
                DoubleAnimation anim = new DoubleAnimation(targetX, new Duration(TimeSpan.FromMilliseconds(260)));
                anim.EasingFunction = CreateCubicEase();
                _sliderThumbTranslate.BeginAnimation(TranslateTransform.XProperty, anim);
            }
            else
            {
                _sliderThumbTranslate.BeginAnimation(TranslateTransform.XProperty, null);
                _sliderThumbTranslate.X = targetX;
            }
        }

        private static void AnimateBrushColor(SolidColorBrush brush, string toHex, int ms)
        {
            if (brush == null) return;
            WpfColor target = ColorFromHex(toHex);
            ColorAnimation anim = new ColorAnimation(target, new Duration(TimeSpan.FromMilliseconds(ms)));
            anim.EasingFunction = CreateCubicEase();
            brush.BeginAnimation(SolidColorBrush.ColorProperty, anim);
        }

        private static void SetBrushColorImmediate(SolidColorBrush brush, string hex)
        {
            if (brush == null) return;
            brush.BeginAnimation(SolidColorBrush.ColorProperty, null);
            brush.Color = ColorFromHex(hex);
        }

        private void SetHeroVisualTheme(string mode, string sliderLabel, string shieldHex, string iconStrokeHex,
            string auroraHex0, string auroraHex1, string dotHex, string trackBgHex, string trackBdHex,
            string thumbBgHex, string actionFgHex)
        {
            _sliderVisualMode = mode;
            if (_sliderActionText != null)
            {
                _sliderActionText.Text = sliderLabel;
                _sliderActionText.Foreground = BrushFromHex(actionFgHex);
            }
            if (_titleShield != null) _titleShield.Fill = BrushFromHex(shieldHex);
            if (_powerIconPath != null) _powerIconPath.Stroke = BrushFromHex(iconStrokeHex);

            bool animate = IsWindowActivelyShown();
            if (animate)
            {
                CubicEase ease = CreateCubicEase();
                Duration auroraDur = new Duration(TimeSpan.FromMilliseconds(280));
                if (_auroraStop0 != null)
                {
                    ColorAnimation a0 = new ColorAnimation(ColorFromHex(auroraHex0), auroraDur);
                    a0.EasingFunction = ease;
                    _auroraStop0.BeginAnimation(GradientStop.ColorProperty, a0);
                }
                if (_auroraStop1 != null)
                {
                    ColorAnimation a1 = new ColorAnimation(ColorFromHex(auroraHex1), auroraDur);
                    a1.EasingFunction = ease;
                    _auroraStop1.BeginAnimation(GradientStop.ColorProperty, a1);
                }

                AnimateBrushColor(_heroStatusDotBrush, dotHex, 240);
                AnimateBrushColor(_sliderTrackBgBrush, trackBgHex, 260);
                AnimateBrushColor(_sliderTrackBorderBrush, trackBdHex, 260);
                AnimateBrushColor(_sliderThumbBgBrush, thumbBgHex, 260);
            }
            else
            {
                if (_auroraStop0 != null)
                {
                    _auroraStop0.BeginAnimation(GradientStop.ColorProperty, null);
                    _auroraStop0.Color = ColorFromHex(auroraHex0);
                }
                if (_auroraStop1 != null)
                {
                    _auroraStop1.BeginAnimation(GradientStop.ColorProperty, null);
                    _auroraStop1.Color = ColorFromHex(auroraHex1);
                }

                SetBrushColorImmediate(_heroStatusDotBrush, dotHex);
                SetBrushColorImmediate(_sliderTrackBgBrush, trackBgHex);
                SetBrushColorImmediate(_sliderTrackBorderBrush, trackBdHex);
                SetBrushColorImmediate(_sliderThumbBgBrush, thumbBgHex);
            }

            SyncHeroSliderThumbPosition(animate);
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

        private Border CreateMetricCard(string label, out TextBlock valueText)
        {
            Border card = CreateGlassCardBorder(13, new Thickness(6, 8, 6, 8));

            StackPanel sp = new StackPanel();
            sp.HorizontalAlignment = WpfHorizontalAlignment.Center;
            sp.VerticalAlignment = VerticalAlignment.Center;

            TextBlock lbl = new TextBlock();
            lbl.Text = label;
            lbl.Foreground = BrushFromHex("#7D8CA6");
            lbl.FontSize = 9.0;
            lbl.FontWeight = FontWeights.SemiBold;
            lbl.HorizontalAlignment = WpfHorizontalAlignment.Center;

            valueText = new TextBlock();
            valueText.Text = "\u2014";
            valueText.Foreground = BrushFromHex("#E2E8F0");
            valueText.FontSize = 13.0;
            valueText.FontWeight = FontWeights.SemiBold;
            valueText.HorizontalAlignment = WpfHorizontalAlignment.Center;
            valueText.Margin = new Thickness(0, 2, 0, 0);

            sp.Children.Add(lbl);
            sp.Children.Add(valueText);
            card.Child = sp;
            return card;
        }

        private WpfCheckBox CreateSettingSwitchRow(StackPanel parent, string title, string sub, ControlTemplate swTemplate, bool dividerAbove)
        {
            if (dividerAbove)
            {
                Border div = new Border();
                div.Height = 1;
                div.Background = BrushFromHex("#18FFFFFF");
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
            t1.Foreground = BrushFromHex("#E2E8F0");
            t1.FontSize = 11.8;
            t1.FontWeight = FontWeights.Medium;

            TextBlock t2 = new TextBlock();
            t2.Text = sub;
            t2.Foreground = BrushFromHex("#7D8CA6");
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

        private static string FormatPreferredProfileShort(string pref)
        {
            if (pref == "xhttp-443") return "XHTTP :443 \u25BE";
            if (pref == "hy2-udp") return "Hysteria2 UDP \u25BE";
            if (pref == "vision-443") return "Vision :443 \u25BE";
            if (pref == "xhttp-8443") return "XHTTP :8443 \u25BE";
            if (pref == "ws-80") return "WS :80 \u25BE";
            if (pref == "mobile-2083") return "Mobile :2083 \u25BE";
            return "Авто \u25BE";
        }

        private void ProfileBtn_Click(object sender, RoutedEventArgs e)
        {
            if (_actionInFlight || _lastStatus == null || !_lastStatus.Online) return;
            System.Windows.Controls.ContextMenu cm = new System.Windows.Controls.ContextMenu();
            cm.Background = WpfBrushes.Transparent;
            cm.BorderThickness = new Thickness(0);
            cm.HasDropShadow = false;
            try
            {
                string cmXaml =
                    "<ControlTemplate xmlns=\"http://schemas.microsoft.com/winfx/2006/xaml/presentation\" xmlns:x=\"http://schemas.microsoft.com/winfx/2006/xaml\" TargetType=\"ContextMenu\">" +
                    "<Border CornerRadius=\"12\" Background=\"#121A2C\" BorderBrush=\"#2A3B5E\" BorderThickness=\"1\" Padding=\"4\" SnapsToDevicePixels=\"True\">" +
                    "<StackPanel IsItemsHost=\"True\" KeyboardNavigation.DirectionalNavigation=\"Cycle\"/>" +
                    "</Border></ControlTemplate>";
                cm.Template = (ControlTemplate)XamlReader.Parse(cmXaml);
            }
            catch { }

            string miXaml =
                "<ControlTemplate xmlns=\"http://schemas.microsoft.com/winfx/2006/xaml/presentation\" xmlns:x=\"http://schemas.microsoft.com/winfx/2006/xaml\" TargetType=\"MenuItem\">" +
                "<Border x:Name=\"bd\" CornerRadius=\"8\" Background=\"Transparent\" Padding=\"10,7,12,7\" SnapsToDevicePixels=\"True\">" +
                "<ContentPresenter ContentSource=\"Header\" VerticalAlignment=\"Center\"/>" +
                "</Border>" +
                "<ControlTemplate.Triggers>" +
                "<Trigger Property=\"IsHighlighted\" Value=\"True\"><Setter TargetName=\"bd\" Property=\"Background\" Value=\"#1F2E4A\"/></Trigger>" +
                "</ControlTemplate.Triggers></ControlTemplate>";
            ControlTemplate miTemplate = null;
            try { miTemplate = (ControlTemplate)XamlReader.Parse(miXaml); } catch { }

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
                string pingSuffix = "";
                int pingMs;
                if (profId != "auto" && _profilePings.TryGetValue(profId, out pingMs))
                {
                    pingSuffix = (pingMs > 0) ? ("  \u2022 " + pingMs + " мс" + (isFastest ? " \u2605" : "")) : "  \u2022 таймаут";
                }
                System.Windows.Controls.MenuItem mi = new System.Windows.Controls.MenuItem();
                if (miTemplate != null) mi.Template = miTemplate;
                mi.Header = (isSel ? "\u2713 " : "   ") + profTitle + pingSuffix;
                mi.Foreground = isSel ? BrushFromHex("#34D399") : (isFastest ? BrushFromHex("#FDE68A") : BrushFromHex("#E2E8F0"));
                mi.FontWeight = (isSel || isFastest) ? FontWeights.SemiBold : FontWeights.Normal;
                mi.FontSize = 11.8;
                mi.Cursor = System.Windows.Input.Cursors.Hand;
                mi.Click += delegate
                {
                    string payload = "{\"profile\":\"" + EscapeJson(profId) + "\"}";
                    string actTitle = (profId == "auto") ? "Перегонка каналов..." : "Смена канала...";
                    string actMsg = (profId == "auto") ? "Подбираем самый быстрый канал (36 КБ гонка)..." : "Применяем выбранный канал подключения...";
                    RunActionPost("/config/profile", payload, actTitle, actMsg);
                };
                cm.Items.Add(mi);
            }

            System.Windows.Controls.Separator sep = new System.Windows.Controls.Separator();
            sep.Margin = new Thickness(6, 4, 6, 4);
            sep.Background = BrushFromHex("#243554");
            cm.Items.Add(sep);

            System.Windows.Controls.MenuItem probeMi = new System.Windows.Controls.MenuItem();
            if (miTemplate != null) probeMi.Template = miTemplate;
            probeMi.Header = _probingProfiles ? "   \u27F3 Проверка всех каналов..." : "   \u27F3 Проверить все каналы";
            probeMi.Foreground = _probingProfiles ? BrushFromHex("#64748B") : BrushFromHex("#93C5FD");
            probeMi.FontWeight = FontWeights.SemiBold;
            probeMi.FontSize = 11.6;
            probeMi.IsEnabled = !_probingProfiles;
            probeMi.Cursor = System.Windows.Input.Cursors.Hand;
            probeMi.Click += delegate
            {
                RunProfilesProbeAsync(true);
            };
            cm.Items.Add(probeMi);

            cm.PlacementTarget = _profileBtn;
            cm.Placement = PlacementMode.Top;
            cm.IsOpen = true;
        }

        private void RunProfilesProbeAsync(bool reopenMenu)
        {
            if (_probingProfiles || _actionInFlight) return;
            _probingProfiles = true;
            _diagText.Text = "Проверяем все 6 каналов (36 КБ тест ~5 с)...";
            _diagText.Foreground = BrushFromHex("#FBBF24");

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
                            _diagText.Foreground = BrushFromHex("#4ADE80");
                        }
                        else
                        {
                            _diagText.Text = "Ни один канал не ответил — проверьте сеть";
                            _diagText.Foreground = BrushFromHex("#F87171");
                        }
                        if (reopenMenu && IsWindowActivelyShown() && _profileBtn != null && _profileBtn.IsEnabled)
                        {
                            ProfileBtn_Click(_profileBtn, null);
                        }
                    }
                    else
                    {
                        _diagText.Text = "Не удалось выполнить проверку каналов";
                        _diagText.Foreground = BrushFromHex("#F87171");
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
                Foreground = BrushFromHex("#E2E8F0"),
                FontSize = 11.8,
                FontWeight = FontWeights.Medium
            };
            btn.Background = BrushFromHex("#19243B");
            btn.BorderBrush = BrushFromHex("#2C3E61");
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
                Foreground = BrushFromHex("#CBD5E1"),
                FontSize = 11.1,
                FontWeight = FontWeights.Medium
            };
            btn.Background = BrushFromHex("#172136");
            btn.BorderBrush = BrushFromHex("#273857");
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
            tb.Foreground = BrushFromHex("#4ADE80");
            DispatcherTimer restore = new DispatcherTimer();
            restore.Interval = TimeSpan.FromMilliseconds(1800);
            restore.Tick += delegate
            {
                restore.Stop();
                if (!_allowClose)
                {
                    tb.Text = originalText;
                    tb.Foreground = BrushFromHex("#CBD5E1");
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
            _geodataBtn.IsEnabled = false;
            _diagText.Text = "Загружаем свежие базы РФ (geosite / geoip)...";
            _diagText.Foreground = BrushFromHex("#FBBF24");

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
                        _diagText.Foreground = BrushFromHex("#F87171");
                        return;
                    }
                    try
                    {
                        JavaScriptSerializer ser = new JavaScriptSerializer();
                        Dictionary<string, object> d = ser.Deserialize<Dictionary<string, object>>(raw);
                        string msg = (d != null && d.ContainsKey("message")) ? (Convert.ToString(d["message"]) ?? "Проверка запущена") : "Проверка запущена";
                        bool running = d != null && d.ContainsKey("running") && Convert.ToBoolean(d["running"]);
                        _diagText.Text = msg;
                        _diagText.Foreground = BrushFromHex(running ? "#38BDF8" : "#FBBF24");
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
                _domainsBtn.IsEnabled = false;
                _diagText.Text = "Применяем правила доменов...";
                _diagText.Foreground = BrushFromHex("#FBBF24");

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
                            _diagText.Foreground = BrushFromHex("#4ADE80");
                            ApplyStatus(st);
                        }
                        else
                        {
                            _diagText.Text = "Не удалось применить правила доменов (служба не отвечает)";
                            _diagText.Foreground = BrushFromHex("#F87171");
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
                empty.Foreground = BrushFromHex("#64748B");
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
                    div.Background = BrushFromHex("#18FFFFFF");
                    _appsListStack.Children.Add(div);
                }

                Grid row = new Grid();
                row.Margin = new Thickness(0, 6, 0, 6);
                row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
                row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
                row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

                // Status dot
                Ellipse dot = new Ellipse();
                dot.Width = 8;
                dot.Height = 8;
                dot.Margin = new Thickness(0, 0, 9, 0);
                dot.VerticalAlignment = VerticalAlignment.Center;
                if (!st.VpnEnabled || !app.Enabled)
                {
                    dot.Fill = BrushFromHex("#475569");
                }
                else if (app.Mode == "discord_tun" || app.Mode == "serein_tun" || app.Mode == "telegram_tun")
                {
                    dot.Fill = (st.TunUp && st.NrptActive) ? BrushFromHex("#22C55E") : BrushFromHex("#F59E0B");
                }
                else
                {
                    dot.Fill = BrushFromHex("#22C55E");
                }
                Grid.SetColumn(dot, 0);

                // Name + Subtitle
                StackPanel info = new StackPanel();
                info.VerticalAlignment = VerticalAlignment.Center;
                info.Margin = new Thickness(0, 0, 8, 0);

                TextBlock nm = new TextBlock();
                nm.Text = app.Name;
                nm.Foreground = app.Enabled ? BrushFromHex("#F1F5F9") : BrushFromHex("#64748B");
                nm.FontSize = 12.2;
                nm.FontWeight = FontWeights.Medium;
                nm.TextTrimming = TextTrimming.CharacterEllipsis;

                TextBlock sub = new TextBlock();
                sub.Text = FormatAppSubtitle(app, st);
                sub.Foreground = BrushFromHex("#7C88A1");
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
                    runBtn.Content = new TextBlock { Text = "\u25B6", Foreground = BrushFromHex("#38BDF8"), FontSize = 10.5 };
                    runBtn.ToolTip = "Запустить через VPN (:" + app.Port + ")";
                    runBtn.Cursor = System.Windows.Input.Cursors.Hand;
                    runBtn.Margin = new Thickness(0, 0, 4, 0);
                    runBtn.Click += delegate { LaunchCustomApp(capturedLaunch); };
                    ctrls.Children.Add(runBtn);
                }

                AppEntry capturedDiag = app;
                WpfButton diagAppBtn = new WpfButton();
                diagAppBtn.Template = _iconBtnTemplate;
                diagAppBtn.Content = new TextBlock { Text = "?", Foreground = BrushFromHex("#94A3B8"), FontSize = 11.5, FontWeight = FontWeights.SemiBold };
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
                    delBtn.Content = new TextBlock { Text = "\u2715", Foreground = BrushFromHex("#F87171"), FontSize = 11 };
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
                _appsListStack.Children.Add(row);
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
            _rescanBrowsersBtn.IsEnabled = false;
            _addAppBtn.IsEnabled = false;
            _diagText.Text = "Ищем и настраиваем установленные браузеры...";
            _diagText.Foreground = BrushFromHex("#FBBF24");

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
                        _diagText.Foreground = BrushFromHex("#4ADE80");
                        ApplyStatus(st);
                    }
                    else
                    {
                        _diagText.Text = "Не удалось обновить список программ (служба не отвечает)";
                        _diagText.Foreground = BrushFromHex("#F87171");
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
                _rescanBrowsersBtn.IsEnabled = false;
                _addAppBtn.IsEnabled = false;
                _diagText.Text = "Добавляем " + reqName + "...";
                _diagText.Foreground = BrushFromHex("#FBBF24");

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
                            _diagText.Foreground = BrushFromHex("#4ADE80");
                            ApplyStatus(st);
                        }
                        else
                        {
                            _diagText.Text = "Не удалось добавить программу (служба не отвечает)";
                            _diagText.Foreground = BrushFromHex("#F87171");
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
            _diagText.Foreground = BrushFromHex("#FBBF24");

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
                            _diagText.Foreground = BrushFromHex("#38BDF8");
                        }
                        else
                        {
                            _diagText.Text = "Не удалось переключить " + app.Name + " (служба не отвечает)";
                            _diagText.Foreground = BrushFromHex("#F87171");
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
            _diagText.Foreground = BrushFromHex("#FBBF24");

            if (app.Mode == "gecko")
            {
                TryConfigureGeckoUserJs(app.Exe, app.Port, false);
            }

            _actionInFlight = true;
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
                        _diagText.Foreground = BrushFromHex("#94A3B8");
                    }
                    else
                    {
                        _diagText.Text = "Не удалось удалить " + app.Name + " (служба не отвечает)";
                        _diagText.Foreground = BrushFromHex("#F87171");
                        _lastAppsSig = "";
                    }
                    ApplyStatus(st);
                    if (!st.Online) RebuildAppsList(_lastStatus ?? new DaemonStatus());
                }));
            });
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

            if (mode == "proxy_env")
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
                    _diagText.Foreground = BrushFromHex("#F87171");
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
                    _diagText.Foreground = BrushFromHex("#FBBF24");
                }
                else
                {
                    _diagText.Text = "Запущено через VPN: " + app.Name + " (:" + app.Port + ")";
                    _diagText.Foreground = BrushFromHex("#4ADE80");
                }
            }
            catch (Exception ex)
            {
                _diagText.Text = "Ошибка запуска: " + ex.Message;
                _diagText.Foreground = BrushFromHex("#F87171");
            }
        }

        private void DiagnoseApp(AppEntry app)
        {
            if (app == null || _lastStatus == null || !_lastStatus.Online || _diagDialogInFlight) return;
            _diagDialogInFlight = true;
            _diagText.Text = "Проверяем соединения " + app.Name + "...";
            _diagText.Foreground = BrushFromHex("#FBBF24");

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
                        _diagText.Foreground = BrushFromHex("#F87171");
                        return;
                    }
                    _diagText.Text = appName + ": " + res.Summary;
                    if (res.Status == "ok") _diagText.Foreground = BrushFromHex("#4ADE80");
                    else if (res.Status == "warn") _diagText.Foreground = BrushFromHex("#FBBF24");
                    else _diagText.Foreground = BrushFromHex("#38BDF8");

                    AppDiagDialog dlg = new AppDiagDialog(
                        this,
                        res,
                        _flatBtnTemplate,
                        delegate() { return CallAppDiagnose(appId); },
                        delegate()
                        {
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
                                    _diagText.Foreground = BrushFromHex("#FBBF24");
                                }
                                else if (after != null && after.Ok)
                                {
                                    _diagText.Text = appName + ": " + after.Summary;
                                    if (after.Status == "ok") _diagText.Foreground = BrushFromHex("#4ADE80");
                                    else if (after.Status == "warn") _diagText.Foreground = BrushFromHex("#FBBF24");
                                    else _diagText.Foreground = BrushFromHex("#38BDF8");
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

        private System.Drawing.Icon BuildShieldTrayIcon(System.Drawing.Color shieldColor, out IntPtr hIcon)
        {
            using (Bitmap bmp = new Bitmap(32, 32, System.Drawing.Imaging.PixelFormat.Format32bppArgb))
            using (Graphics g = Graphics.FromImage(bmp))
            {
                g.SmoothingMode = System.Drawing.Drawing2D.SmoothingMode.AntiAlias;
                g.Clear(System.Drawing.Color.Transparent);

                using (System.Drawing.SolidBrush bg = new System.Drawing.SolidBrush(System.Drawing.Color.FromArgb(255, 17, 23, 37)))
                using (System.Drawing.Drawing2D.GraphicsPath path = new System.Drawing.Drawing2D.GraphicsPath())
                {
                    path.AddEllipse(1, 1, 30, 30);
                    g.FillPath(bg, path);
                }

                using (System.Drawing.Drawing2D.GraphicsPath shield = new System.Drawing.Drawing2D.GraphicsPath())
                {
                    shield.AddBezier(16f, 5f, 20f, 6f, 25f, 8f, 25f, 8f);
                    shield.AddBezier(25f, 8f, 25f, 19f, 20f, 24f, 16f, 27f);
                    shield.AddBezier(16f, 27f, 12f, 24f, 7f, 19f, 7f, 8f);
                    shield.AddBezier(7f, 8f, 7f, 8f, 12f, 6f, 16f, 5f);
                    shield.CloseFigure();

                    using (System.Drawing.SolidBrush sb = new System.Drawing.SolidBrush(shieldColor))
                    {
                        g.FillPath(sb, shield);
                    }
                }

                using (System.Drawing.Pen wp = new System.Drawing.Pen(System.Drawing.Color.White, 2.3f))
                {
                    wp.StartCap = System.Drawing.Drawing2D.LineCap.Round;
                    wp.EndCap = System.Drawing.Drawing2D.LineCap.Round;
                    wp.LineJoin = System.Drawing.Drawing2D.LineJoin.Round;
                    g.DrawLines(wp, new System.Drawing.PointF[]
                    {
                        new System.Drawing.PointF(11.5f, 15.8f),
                        new System.Drawing.PointF(14.8f, 19.2f),
                        new System.Drawing.PointF(20.8f, 12.8f)
                    });
                }

                hIcon = bmp.GetHicon();
                return System.Drawing.Icon.FromHandle(hIcon);
            }
        }

        private void InitTrayIcon()
        {
            _icoOn = BuildShieldTrayIcon(System.Drawing.Color.FromArgb(255, 34, 197, 94), out _hIcoOn);
            _icoOff = BuildShieldTrayIcon(System.Drawing.Color.FromArgb(255, 100, 116, 139), out _hIcoOff);
            _icoWarn = BuildShieldTrayIcon(System.Drawing.Color.FromArgb(255, 245, 158, 11), out _hIcoWarn);

            WinForms.ContextMenuStrip menu = new WinForms.ContextMenuStrip();
            WinForms.ToolStripMenuItem openItem = new WinForms.ToolStripMenuItem("Открыть UnityMesh VPN");
            openItem.Font = new System.Drawing.Font(openItem.Font, System.Drawing.FontStyle.Bold);
            openItem.Click += delegate { Dispatcher.BeginInvoke(new Action(ShowAndActivate)); };

            _trayToggleItem = new WinForms.ToolStripMenuItem("Включить VPN");
            _trayToggleItem.Click += delegate { Dispatcher.BeginInvoke(new Action(ToggleVpnFromMenu)); };

            _trayReconnectItem = new WinForms.ToolStripMenuItem("Переподключить");
            _trayReconnectItem.Click += delegate { Dispatcher.BeginInvoke(new Action(TriggerReconnect)); };

            _trayChannelMenu = new WinForms.ToolStripMenuItem("Канал подключения");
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
                        if (_actionInFlight || _lastStatus == null || !_lastStatus.Online) return;
                        string payload = "{\"profile\":\"" + EscapeJson(cid) + "\"}";
                        RunActionPost("/config/profile", payload, "Смена канала...", "Применяем канал подключения...");
                    }));
                };
                _trayChannelItems[cid] = ci;
                _trayChannelMenu.DropDownItems.Add(ci);
            }

            _trayBypassRuItem = new WinForms.ToolStripMenuItem("Сайты РФ напрямую");
            _trayBypassRuItem.Click += delegate
            {
                Dispatcher.BeginInvoke(new Action(delegate()
                {
                    if (_actionInFlight || _bypassRuInFlight || _lastStatus == null || !_lastStatus.Online) return;
                    bool nextBypass = !_lastStatus.BypassRu;
                    RunActionPost(nextBypass ? "/config/bypass_ru/on" : "/config/bypass_ru/off", null,
                        nextBypass ? "Обход РФ..." : "Отключаем обход РФ...",
                        "Перестраиваем маршруты Xray...");
                }));
            };

            WinForms.ToolStripMenuItem updateItem = new WinForms.ToolStripMenuItem("Обновить UnityMesh VPN");
            updateItem.Click += delegate { Dispatcher.BeginInvoke(new Action(LaunchUpdater)); };

            WinForms.ToolStripMenuItem exitItem = new WinForms.ToolStripMenuItem("Выключить VPN и выйти");
            exitItem.Click += delegate { Dispatcher.BeginInvoke(new Action(ExitApplication)); };

            menu.Items.Add(openItem);
            menu.Items.Add(_trayToggleItem);
            menu.Items.Add(_trayReconnectItem);
            menu.Items.Add(_trayChannelMenu);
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
                    if (_showEvent.WaitOne(500))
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
                Duration dur = new Duration(TimeSpan.FromMilliseconds(150));
                CubicEase ease = CreateCubicEase();

                DoubleAnimation opAnim = new DoubleAnimation(0.0, 1.0, dur);
                opAnim.EasingFunction = ease;
                _rootCard.BeginAnimation(UIElement.OpacityProperty, opAnim);

                DoubleAnimation yAnim = new DoubleAnimation(8.0, 0.0, dur);
                yAnim.EasingFunction = ease;
                _rootTranslate.BeginAnimation(TranslateTransform.YProperty, yAnim);
            }

            SyncHeroSliderThumbPosition(false);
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
            if (_icoOn != null) { _icoOn.Dispose(); _icoOn = null; }
            if (_icoOff != null) { _icoOff.Dispose(); _icoOff = null; }
            if (_icoWarn != null) { _icoWarn.Dispose(); _icoWarn = null; }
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
            _statusTitle.Foreground = BrushFromHex("#FBBF24");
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
            if (_actionInFlight || _pollInFlight) return;
            _pollInFlight = true;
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
                if (_actionInFlight) return;
                DaemonStatus st = (t.Exception == null) ? t.Result : new DaemonStatus();
                this.Dispatcher.BeginInvoke(new Action(delegate()
                {
                    if (!_allowClose && !_actionInFlight) ApplyStatus(st);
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

        private static string EscapeJson(string s)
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
            DaemonStatus status = new DaemonStatus();
            try
            {
                string json = CallDaemonRawJson(method, path, jsonBody, timeoutMs);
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

        private static bool GetBool(Dictionary<string, object> d, string key)
        {
            object val;
            if (d.TryGetValue(key, out val) && val is bool) return (bool)val;
            return false;
        }

        private static int GetInt(Dictionary<string, object> d, string key)
        {
            object val;
            if (d.TryGetValue(key, out val) && val != null)
            {
                int n;
                if (int.TryParse(val.ToString(), out n)) return n;
            }
            return 0;
        }

        private static string GetStr(Dictionary<string, object> d, string key)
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
                    return;
                }
                _lastStatus = st;
                if (_lastHeroVisualState != "offline")
                {
                    _lastHeroVisualState = "offline";
                    _daemonBanner.Visibility = Visibility.Visible;
                    _powerButton.IsEnabled = false;
                    _profileBtn.IsEnabled = false;
                    _profileBtnText.Text = "\u2014";
                    _domainsBtn.IsEnabled = false;
                    _domainsBtnText.Text = "Настроить";
                    if (_leakCheckBtn != null) _leakCheckBtn.IsEnabled = false;
                    if (_geodataBtn != null) _geodataBtn.IsEnabled = false;
                    _reconnectBtn.IsEnabled = false;
                    if (_repairBtn != null) _repairBtn.IsEnabled = false;
                    _rescanBrowsersBtn.IsEnabled = false;
                    _addAppBtn.IsEnabled = false;

                    SetHeroDotPulse(false);
                    SetHeroVisualTheme("off", "Служба не запущена", "#F59E0B", "#FBBF24",
                        "#38F59E0B", "#14D97706", "#F59E0B",
                        "#2B1E10", "#B45309", "#3B2714", "#FDE68A");

                    _statusTitle.Text = "Служба не запущена";
                    _statusTitle.Foreground = BrushFromHex("#F59E0B");
                    _lastHeroSub = "";
                    _statusSub.Text = "Нажмите \u00abЗапустить (UAC)\u00bb выше";
                    _statusSub.ToolTip = null;
                    _uptimeText.Text = "Нет связи";
                    _uptimeText.Foreground = BrushFromHex("#F59E0B");
                    _pingText.Text = "\u2014";
                    _pingText.Foreground = BrushFromHex("#64748B");
                    if (_pingPill != null) _pingPill.BorderBrush = BrushFromHex("#243554");
                }
                ResetTrafficDisplay();

                SetBadge(_gamesBadge, _gamesBadgeText, "Нет службы", "#1E2436", "#94A3B8");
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
                    if (_trayBypassRuItem != null) _trayBypassRuItem.Enabled = false;
                }
                return;
            }

            _consecutiveOfflinePolls = 0;
            _lastStatus = st;
            if (!string.IsNullOrEmpty(st.ServerHost))
            {
                _vpnServerHost = st.ServerHost;
            }

            if (_daemonBanner.Visibility != Visibility.Collapsed) _daemonBanner.Visibility = Visibility.Collapsed;
            bool controlsReady = !st.Starting;
            if (_powerButton.IsEnabled != controlsReady) _powerButton.IsEnabled = controlsReady;
            if (_profileBtn.IsEnabled != controlsReady) _profileBtn.IsEnabled = controlsReady;
            _profileBtnText.Text = FormatPreferredProfileShort(st.PreferredProfile);
            if (_domainsBtn.IsEnabled != controlsReady) _domainsBtn.IsEnabled = controlsReady;
            int domRulesCnt = ((st.CustomDirectDomains != null) ? st.CustomDirectDomains.Count : 0) +
                              ((st.CustomProxyDomains != null) ? st.CustomProxyDomains.Count : 0);
            _domainsBtnText.Text = (domRulesCnt > 0) ? ("Настроить (" + domRulesCnt + ")") : "Настроить";
            if (_leakCheckBtn != null && _leakCheckBtn.IsEnabled != controlsReady) _leakCheckBtn.IsEnabled = controlsReady;
            if (_geodataBtn != null && _geodataBtn.IsEnabled != controlsReady) _geodataBtn.IsEnabled = controlsReady;
            if (_reconnectBtn.IsEnabled != controlsReady) _reconnectBtn.IsEnabled = controlsReady;
            if (_repairBtn != null && !_repairBtn.IsEnabled) _repairBtn.IsEnabled = true;
            if (_rescanBrowsersBtn.IsEnabled != controlsReady) _rescanBrowsersBtn.IsEnabled = controlsReady;
            if (_addAppBtn.IsEnabled != controlsReady) _addAppBtn.IsEnabled = controlsReady;

            _updatingUi = true;
            try
            {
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
                    pinTag = (st.PreferredProfile == st.ActiveProfile)
                        ? " \u2022 закреплён"
                        : " \u2022 резерв (аварийно)";
                }
                string heroSub = "Финляндия \u2022 " + profLabel + pinTag;
                if (_lastHeroVisualState != "on")
                {
                    _lastHeroVisualState = "on";
                    SetHeroDotPulse(false);
                    SetHeroVisualTheme("on", "VPN активен \u2022 Выключить", "#10B981", "#064E3B",
                        "#4210B981", "#1806B6D4", "#34D399",
                        "#10382A", "#22C55E", "#34D399", "#A7F3D0");

                    _statusTitle.Text = "Подключено";
                    _statusTitle.Foreground = BrushFromHex("#34D399");
                    if (_pingPill != null) _pingPill.BorderBrush = BrushFromHex("#235443");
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
                    WpfBrush upFg = BrushFromHex("#E2E8F0");
                    if (_uptimeText.Text != upStr) _uptimeText.Text = upStr;
                    if (!object.ReferenceEquals(_uptimeText.Foreground, upFg)) _uptimeText.Foreground = upFg;

                    string pingStr = (st.LatencyMs > 0) ? (st.LatencyMs + " мс") : "\u2014";
                    WpfBrush pingFg = (st.LatencyMs > 0)
                        ? ((st.LatencyMs <= 120) ? BrushFromHex("#4ADE80") : BrushFromHex("#FBBF24"))
                        : BrushFromHex("#64748B");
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
                        string chShort = FormatPreferredProfileShort(curChTray).Replace(" \u25BE", "");
                        string wantChTitle = "Канал: " + chShort;
                        if (_trayChannelMenu.Text != wantChTitle) _trayChannelMenu.Text = wantChTitle;
                        foreach (KeyValuePair<string, WinForms.ToolStripMenuItem> kv in _trayChannelItems)
                        {
                            if (kv.Value.Checked != (kv.Key == curChTray)) kv.Value.Checked = (kv.Key == curChTray);
                        }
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
                    SetHeroVisualTheme("off", "Подключаемся...", "#F59E0B", "#FBBF24",
                        "#38F59E0B", "#14D97706", "#F59E0B",
                        "#2B1E10", "#B45309", "#3B2714", "#FDE68A");

                    _statusTitle.Text = "Подключаемся...";
                    _statusTitle.Foreground = BrushFromHex("#FBBF24");
                    _lastHeroSub = "";
                    _statusSub.Text = "Запуск службы и выбор быстрого канала...";
                    _statusSub.ToolTip = null;
                    if (_pingPill != null) _pingPill.BorderBrush = BrushFromHex("#243554");
                }
                string startUp = "Запуск...";
                WpfBrush startFg = BrushFromHex("#FBBF24");
                if (_uptimeText.Text != startUp) _uptimeText.Text = startUp;
                if (!object.ReferenceEquals(_uptimeText.Foreground, startFg)) _uptimeText.Foreground = startFg;
                WpfBrush startDashFg = BrushFromHex("#64748B");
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
                    SetHeroVisualTheme("off", "Включить VPN", "#64748B", "#94A3B8",
                        "#2464748B", "#0A334155", "#64748B",
                        "#1A2234", "#334155", "#24314A", "#CBD5E1");

                    _statusTitle.Text = "Отключено";
                    _statusTitle.Foreground = BrushFromHex("#CBD5E1");
                    _lastHeroSub = "";
                    _statusSub.Text = "Xray и Sing-Box остановлены \u2022 нет конфликтов с др. VPN";
                    _statusSub.ToolTip = null;
                    if (_pingPill != null) _pingPill.BorderBrush = BrushFromHex("#243554");
                }
                string offUp = "Остановлен";
                WpfBrush offFg = BrushFromHex("#94A3B8");
                if (_uptimeText.Text != offUp) _uptimeText.Text = offUp;
                if (!object.ReferenceEquals(_uptimeText.Foreground, offFg)) _uptimeText.Foreground = offFg;

                WpfBrush dashFg = BrushFromHex("#64748B");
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
                        string chShortOff = FormatPreferredProfileShort(curChTrayOff).Replace(" \u25BE", "");
                        string wantChTitleOff = "Канал: " + chShortOff;
                        if (_trayChannelMenu.Text != wantChTitleOff) _trayChannelMenu.Text = wantChTitleOff;
                        foreach (KeyValuePair<string, WinForms.ToolStripMenuItem> kv in _trayChannelItems)
                        {
                            if (kv.Value.Checked != (kv.Key == curChTrayOff)) kv.Value.Checked = (kv.Key == curChTrayOff);
                        }
                    }
                    if (_trayBypassRuItem != null)
                    {
                        _trayBypassRuItem.Enabled = true;
                        if (_trayBypassRuItem.Checked != st.BypassRu) _trayBypassRuItem.Checked = st.BypassRu;
                    }
                }
            }

            if (string.IsNullOrEmpty(st.DefaultRouteIface))
            {
                SetBadge(_gamesBadge, _gamesBadgeText, "Нет маршрута", "#2A1F10", "#FBBF24");
            }
            else if (!IsVpnInterface(st.DefaultRouteIface))
            {
                SetBadge(_gamesBadge, _gamesBadgeText, "Напрямую \u2022 " + st.DefaultRouteIface, "#122D21", "#4ADE80");
            }
            else
            {
                SetBadge(_gamesBadge, _gamesBadgeText, "Маршрут: " + st.DefaultRouteIface, "#2A1F10", "#FBBF24");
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
                WpfBrush muted = BrushFromHex("#64748B");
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
            WpfBrush spdFg = ((downBps + upBps) > 4096.0) ? BrushFromHex("#38BDF8") : BrushFromHex("#CBD5E1");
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

        private void SetTransitioningState(string title, string sub)
        {
            _actionInFlight = true;
            _lastHeroVisualState = "transition";
            _powerButton.IsEnabled = false;
            _profileBtn.IsEnabled = false;
            _domainsBtn.IsEnabled = false;
            _reconnectBtn.IsEnabled = false;
            if (_repairBtn != null) _repairBtn.IsEnabled = false;
            _rescanBrowsersBtn.IsEnabled = false;
            _addAppBtn.IsEnabled = false;

            SetHeroVisualTheme("transition", title, "#F59E0B", "#0F172A",
                "#3CF59E0B", "#14D97706", "#FBBF24",
                "#332411", "#D97706", "#FBBF24", "#FDE68A");
            SetHeroDotPulse(true);

            _statusTitle.Text = title;
            _statusTitle.Foreground = BrushFromHex("#FBBF24");
            _lastHeroSub = "";
            _statusSub.Text = sub;
            _statusSub.ToolTip = null;
            _uptimeText.Text = "...";
            _uptimeText.Foreground = BrushFromHex("#FBBF24");
            _pingText.Text = "...";
            _pingText.Foreground = BrushFromHex("#FBBF24");
            if (_pingPill != null) _pingPill.BorderBrush = BrushFromHex("#473517");

            if (_trayIcon != null && _lastTrayMode != "transition")
            {
                _lastTrayMode = "transition";
                _trayIcon.Icon = _icoWarn;
                _trayToggleItem.Enabled = false;
                _trayReconnectItem.Enabled = false;
            }
        }

        private void RunActionPost(string path, string jsonBody, string title, string sub)
        {
            if (_actionInFlight) return;
            SetTransitioningState(title, sub);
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
                    ApplyStatus(st);
                    if (!st.Online && !_allowClose)
                    {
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
            if (_lastStatus == null || !_lastStatus.Online) return;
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
            PowerButton_Click(this, new RoutedEventArgs());
        }

        private void ToggleVpnFromTrayOrHotkey()
        {
            if (_actionInFlight || _lastStatus == null || !_lastStatus.Online) return;
            if (!IsWindowActivelyShown() && _trayIcon != null)
            {
                string tip = _lastStatus.VpnEnabled ? "Выключаем UnityMesh VPN..." : "Подключаем UnityMesh VPN...";
                _trayIcon.ShowBalloonTip(1500, "UnityMesh VPN", tip, WinForms.ToolTipIcon.Info);
            }
            PowerButton_Click(this, new RoutedEventArgs());
        }

        private void TriggerReconnect()
        {
            if (_lastStatus == null || !_lastStatus.Online) return;
            RunActionPost("/vpn/reconnect", null, "Переключение канала...", "Ищем лучший рабочий канал...");
        }

        private void ReconnectBtn_Click(object sender, RoutedEventArgs e)
        {
            TriggerReconnect();
        }

        private void RepairBtn_Click(object sender, RoutedEventArgs e)
        {
            if (_lastStatus == null || !_lastStatus.Online || _actionInFlight) return;
            RunActionPost("/service/repair", null, "Восстановление...", "Сбрасываем NRPT/DNS, политики и перезапускаем службу");
        }

        private static string BuildInlineUninstallFallbackScript()
        {
            StringBuilder sb = new StringBuilder();
            sb.AppendLine("param([switch]$PauseOnEnd)");
            sb.AppendLine("$ErrorActionPreference = 'Continue'");
            sb.AppendLine("try { [Console]::OutputEncoding = [System.Text.Encoding]::UTF8 } catch {}");
            sb.AppendLine("$base = 'C:\\Users\\Public\\Documents\\UnityMeshVPN'");
            sb.AppendLine("Get-Process -Name 'UnityMeshVPN' -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue");
            sb.AppendLine("$t = Get-ScheduledTask -TaskName 'UnityMeshVPN' -ErrorAction SilentlyContinue");
            sb.AppendLine("if ($t) { Stop-ScheduledTask -TaskName 'UnityMeshVPN' -ErrorAction SilentlyContinue; Unregister-ScheduledTask -TaskName 'UnityMeshVPN' -Confirm:$false -ErrorAction SilentlyContinue }");
            sb.AppendLine("Get-CimInstance Win32_Process -ErrorAction SilentlyContinue | Where-Object { $_.ExecutablePath -like '*UnityMeshVPN*' -or ($_.CommandLine -and $_.CommandLine -like '*UnityMeshVPN*') } | ForEach-Object { if ($_.ProcessId -ne $PID) { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue } }");
            sb.AppendLine("Get-DnsClientNrptRule -ErrorAction SilentlyContinue | Where-Object { $_.Comment -eq 'UnityMeshDiscord' } | Remove-DnsClientNrptRule -Force -ErrorAction SilentlyContinue");
            sb.AppendLine("foreach ($pk in @('HKLM:\\SOFTWARE\\Policies\\Microsoft\\Edge','HKLM:\\SOFTWARE\\Policies\\Google\\Chrome','HKLM:\\SOFTWARE\\Policies\\BraveSoftware\\Brave','HKLM:\\SOFTWARE\\Policies\\Vivaldi','HKLM:\\SOFTWARE\\Policies\\Chromium')) {");
            sb.AppendLine("  $o = Get-ItemProperty -Path $pk -Name 'ProxySettings' -ErrorAction SilentlyContinue");
            sb.AppendLine("  if ($o -and ([string]$o.ProxySettings -match '127\\.0\\.0\\.1:108\\d\\d')) { Remove-ItemProperty -Path $pk -Name 'ProxySettings','WebRtcIPHandling','WebRtcLocalhostIpHandling','DnsOverHttpsMode' -ErrorAction SilentlyContinue }");
            sb.AppendLine("}");
            sb.AppendLine("Remove-Item -LiteralPath 'HKLM:\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\UnityMeshVPN' -Recurse -Force -ErrorAction SilentlyContinue");
            sb.AppendLine("Get-ChildItem 'C:\\Users' -Directory -ErrorAction SilentlyContinue | ForEach-Object { $u = $_.FullName; foreach ($ud in @(\"$u\\AppData\\Local\\UnityMeshVPN-Updater\", \"$u\\AppData\\Local\\UnityMeshVPN-Setup\")) { if (Test-Path -LiteralPath $ud) { Remove-Item -LiteralPath $ud -Recurse -Force -ErrorAction SilentlyContinue } } }");
            sb.AppendLine("if (Test-Path -LiteralPath $base) { Start-Sleep -Milliseconds 400; Remove-Item -LiteralPath $base -Recurse -Force -ErrorAction SilentlyContinue }");
            sb.AppendLine("ipconfig /flushdns | Out-Null");
            sb.AppendLine("Write-Output 'UnityMeshVPN uninstalled cleanly.'");
            sb.AppendLine("if ($PSCommandPath -and (Test-Path -LiteralPath $PSCommandPath)) { Remove-Item -LiteralPath $PSCommandPath -Force -ErrorAction SilentlyContinue }");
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
                _diagText.Foreground = BrushFromHex("#F87171");
            }
        }

        private void DiagBtn_Click(object sender, RoutedEventArgs e)
        {
            _diagBtn.IsEnabled = false;
            _diagText.Text = "Измеряем прямой IP, VPN IP и пинг...";
            _diagText.Foreground = BrushFromHex("#FBBF24");
            int seq = Interlocked.Increment(ref _diagSeq);
            string diagHost = _vpnServerHost;
            int diagPort = (_lastStatus != null && _lastStatus.ActivePort > 0) ? _lastStatus.ActivePort : _vpnServerPort;
            bool vpnOn = (_lastStatus != null && _lastStatus.Online && _lastStatus.VpnEnabled);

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
                        _diagText.Foreground = BrushFromHex("#38BDF8");
                    }
                    else
                    {
                        _diagText.Text = "Не удалось выполнить проверку сети";
                        _diagText.Foreground = BrushFromHex("#F87171");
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
            System.Windows.Controls.ContextMenu cm = new System.Windows.Controls.ContextMenu();
            cm.Background = WpfBrushes.Transparent;
            cm.BorderThickness = new Thickness(0);
            cm.HasDropShadow = false;
            try
            {
                string cmXaml =
                    "<ControlTemplate xmlns=\"http://schemas.microsoft.com/winfx/2006/xaml/presentation\" xmlns:x=\"http://schemas.microsoft.com/winfx/2006/xaml\" TargetType=\"ContextMenu\">" +
                    "<Border CornerRadius=\"12\" Background=\"#121A2C\" BorderBrush=\"#2A3B5E\" BorderThickness=\"1\" Padding=\"4\" SnapsToDevicePixels=\"True\">" +
                    "<StackPanel IsItemsHost=\"True\" KeyboardNavigation.DirectionalNavigation=\"Cycle\"/>" +
                    "</Border></ControlTemplate>";
                cm.Template = (ControlTemplate)XamlReader.Parse(cmXaml);
            }
            catch { }

            string miXaml =
                "<ControlTemplate xmlns=\"http://schemas.microsoft.com/winfx/2006/xaml/presentation\" xmlns:x=\"http://schemas.microsoft.com/winfx/2006/xaml\" TargetType=\"MenuItem\">" +
                "<Border x:Name=\"bd\" CornerRadius=\"8\" Background=\"Transparent\" Padding=\"10,7,12,7\" SnapsToDevicePixels=\"True\">" +
                "<ContentPresenter ContentSource=\"Header\" VerticalAlignment=\"Center\"/>" +
                "</Border>" +
                "<ControlTemplate.Triggers>" +
                "<Trigger Property=\"IsHighlighted\" Value=\"True\"><Setter TargetName=\"bd\" Property=\"Background\" Value=\"#1F2E4A\"/></Trigger>" +
                "</ControlTemplate.Triggers></ControlTemplate>";
            ControlTemplate miTemplate = null;
            try { miTemplate = (ControlTemplate)XamlReader.Parse(miXaml); } catch { }

            string[,] opts = new string[,]
            {
                { "http://127.0.0.1:10813",   "HTTP — http://127.0.0.1:10813" },
                { "socks5://127.0.0.1:10808", "SOCKS5 — socks5://127.0.0.1:10808 (UDP)" },
                { "127.0.0.1:10813",          "Адрес HTTP — 127.0.0.1:10813" },
                { "127.0.0.1:10808",          "Адрес SOCKS5 — 127.0.0.1:10808" }
            };
            for (int i = 0; i < opts.GetLength(0); i++)
            {
                string val = opts[i, 0];
                string title = opts[i, 1];
                System.Windows.Controls.MenuItem mi = new System.Windows.Controls.MenuItem();
                if (miTemplate != null) mi.Template = miTemplate;
                mi.Header = title;
                mi.Foreground = BrushFromHex("#E2E8F0");
                mi.FontSize = 11.8;
                mi.Cursor = System.Windows.Input.Cursors.Hand;
                mi.Click += delegate
                {
                    try
                    {
                        CopyTextToClipboardSafe(val);
                        FlashButtonLabel(_copyProxyBtn, "\u2713 Скопировано", "Прокси \u25BE");
                        _diagText.Text = "Скопировано: " + val;
                        _diagText.Foreground = BrushFromHex("#4ADE80");
                    }
                    catch (Exception ex)
                    {
                        _diagText.Text = "Не удалось скопировать: " + ex.Message;
                        _diagText.Foreground = BrushFromHex("#F87171");
                    }
                };
                cm.Items.Add(mi);
            }
            cm.PlacementTarget = _copyProxyBtn;
            cm.Placement = PlacementMode.Top;
            cm.IsOpen = true;
        }

        private void CopyReportBtn_Click(object sender, RoutedEventArgs e)
        {
            _copyReportBtn.IsEnabled = false;
            _diagText.Text = "Собираем диагностический отчёт...";
            _diagText.Foreground = BrushFromHex("#FBBF24");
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
                            _diagText.Foreground = BrushFromHex("#4ADE80");
                        }
                        catch (Exception ex)
                        {
                            _diagText.Text = "Ошибка буфера обмена: " + ex.Message;
                            _diagText.Foreground = BrushFromHex("#F87171");
                        }
                    }
                    else
                    {
                        _diagText.Text = "Не удалось собрать отчёт";
                        _diagText.Foreground = BrushFromHex("#F87171");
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
                    _verBadge.Background = BrushFromHex("#123124");
                    _verBadge.BorderBrush = BrushFromHex("#22C55E");
                    _verBadge.Cursor = System.Windows.Input.Cursors.Hand;
                    _verBadgeText.Text = "\u2191 v" + _availableUpdateVer;
                    _verBadgeText.Foreground = BrushFromHex("#34D399");
                    _verBadge.ToolTip = "Доступна новая версия v" + _availableUpdateVer + " \u2014 нажмите для быстрого обновления";
                }
                else
                {
                    _verBadge.Visibility = string.IsNullOrEmpty(_appVersion) ? Visibility.Collapsed : Visibility.Visible;
                    _verBadge.Background = BrushFromHex("#14253E");
                    _verBadge.BorderBrush = BrushFromHex("#284770");
                    _verBadge.Cursor = System.Windows.Input.Cursors.Arrow;
                    _verBadgeText.Text = string.IsNullOrEmpty(_appVersion) ? "" : ("v" + _appVersion);
                    _verBadgeText.Foreground = BrushFromHex("#38BDF8");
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
                    _updateBtn.Background = BrushFromHex("#123C2B");
                    _updateBtn.BorderBrush = BrushFromHex("#22C55E");
                    if (btnTb != null)
                    {
                        btnTb.Text = "Обновить v" + _availableUpdateVer;
                        btnTb.Foreground = BrushFromHex("#A7F3D0");
                    }
                }
                else
                {
                    _updateBtn.Background = BrushFromHex("#172136");
                    _updateBtn.BorderBrush = BrushFromHex("#273857");
                    if (btnTb != null)
                    {
                        btnTb.Text = "Обновить";
                        btnTb.Foreground = BrushFromHex("#CBD5E1");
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
                    _diagText.Foreground = BrushFromHex("#FBBF24");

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
                                _diagText.Foreground = BrushFromHex("#4ADE80");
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
                                _diagText.Foreground = BrushFromHex("#FBBF24");
                            }
                            else
                            {
                                _diagText.Text = "Не удалось проверить обновления (проверьте интернет или GitHub-токен)";
                                _diagText.Foreground = BrushFromHex("#F87171");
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
                    _diagText.Foreground = BrushFromHex("#FBBF24");
                    return;
                }
                ProcessStartInfo psiBat = new ProcessStartInfo();
                psiBat.FileName = updaterPath;
                psiBat.WorkingDirectory = updaterDir;
                psiBat.UseShellExecute = true;
                Process.Start(psiBat);
                _diagText.Text = "Запущено обновление с GitHub \u2014 подтвердите UAC в открывшемся окне";
                _diagText.Foreground = BrushFromHex("#38BDF8");
            }
            catch (Exception ex)
            {
                _updateCheckInFlight = false;
                _updateBtn.IsEnabled = true;
                _diagText.Text = "Ошибка запуска обновления: " + ex.Message;
                _diagText.Foreground = BrushFromHex("#F87171");
            }
        }

        private void AnimateUpdateProgress(double targetPct)
        {
            if (_updateProgressBar == null) return;
            double clamped = Math.Max(0.0, Math.Min(100.0, targetPct));
            if (IsWindowActivelyShown())
            {
                DoubleAnimation anim = new DoubleAnimation(clamped, new Duration(TimeSpan.FromMilliseconds(220)));
                anim.EasingFunction = CreateCubicEase();
                _updateProgressBar.BeginAnimation(System.Windows.Controls.Primitives.RangeBase.ValueProperty, anim);
            }
            else
            {
                _updateProgressBar.BeginAnimation(System.Windows.Controls.Primitives.RangeBase.ValueProperty, null);
                _updateProgressBar.Value = clamped;
            }
        }

        private void StartSilentUpdater(string updaterPs1, string targetVer)
        {
            if (_silentUpdateInFlight) return;
            _silentUpdateInFlight = true;
            _updateBtn.IsEnabled = false;
            string hdrVer = string.IsNullOrEmpty(targetVer) ? "" : (" до v" + targetVer);
            if (_updateProgressCard != null) _updateProgressCard.Visibility = Visibility.Visible;
            AnimateUpdateProgress(8.0);
            if (_updateProgressText != null) _updateProgressText.Text = "Подготовка обновления" + hdrVer + "...";
            _diagText.Text = "Тихое обновление" + hdrVer + "...";
            _diagText.Foreground = BrushFromHex("#38BDF8");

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
                                    _diagText.Foreground = BrushFromHex("#38BDF8");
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
                        p.WaitForExit();
                        exitCode = p.ExitCode;
                    }
                }
                catch (Exception ex)
                {
                    lastErr = ex.Message;
                }

                this.Dispatcher.BeginInvoke(new Action(delegate()
                {
                    _silentUpdateInFlight = false;
                    if (_allowClose) return;
                    _updateBtn.IsEnabled = true;
                    if (exitCode == 0 || !string.IsNullOrEmpty(doneVer))
                    {
                        AnimateUpdateProgress(100.0);
                        if (_updateProgressText != null) _updateProgressText.Text = "Обновлено до v" + (string.IsNullOrEmpty(doneVer) ? targetVer : doneVer);
                        SetAvailableUpdateBadge("");
                        _diagText.Text = "Обновление завершено";
                        _diagText.Foreground = BrushFromHex("#4ADE80");
                        if (!IsWindowActivelyShown() && _trayIcon != null)
                        {
                            _trayIcon.ShowBalloonTip(3000, "UnityMesh VPN", "Обновление успешно установлено", WinForms.ToolTipIcon.Info);
                        }
                    }
                    else
                    {
                        if (_updateProgressCard != null) _updateProgressCard.Visibility = Visibility.Collapsed;
                        _diagText.Text = string.IsNullOrEmpty(lastErr) ? "Не удалось установить обновление" : ("Ошибка обновления: " + lastErr);
                        _diagText.Foreground = BrushFromHex("#F87171");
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
                sb.AppendLine("Options: BypassRu=" + st.BypassRu + " | AutostartVpn=" + st.AutostartVpn +
                    " | CustomDirect=" + ((st.CustomDirectDomains != null) ? st.CustomDirectDomains.Count : 0) +
                    " | CustomProxy=" + ((st.CustomProxyDomains != null) ? st.CustomProxyDomains.Count : 0));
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

            return RedactSensitiveText(sb.ToString());
        }

        private void StartServiceBtn_Click(object sender, RoutedEventArgs e)
        {
            _startSvcBtn.IsEnabled = false;
            _diagText.Text = "Запускаем службу (подтвердите UAC)...";
            _diagText.Foreground = BrushFromHex("#FBBF24");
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
                        _diagText.Foreground = BrushFromHex("#34D399");
                    }
                    else if (ec > 0)
                    {
                        _diagText.Text = "Служба ещё запускается или заблокирована (код " + ec + ") \u2014 см. logs\\install.log";
                        _diagText.Foreground = BrushFromHex("#FBBF24");
                    }
                    else
                    {
                        _diagText.Text = "Запуск службы отменён";
                        _diagText.Foreground = BrushFromHex("#94A3B8");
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
                        _diagText.Foreground = BrushFromHex("#38BDF8");
                        if (!_actionInFlight) ApplyStatus(st);
                    }
                    else
                    {
                        _diagText.Text = enable
                            ? "Автозапуск включён локально (служба не ответила)"
                            : "Автозапуск отключён локально (служба не ответила)";
                        _diagText.Foreground = BrushFromHex("#FBBF24");
                    }
                }));
            });
        }

        private void SwBypassRu_Changed(object sender, RoutedEventArgs e)
        {
            if (_updatingUi || _bypassRuInFlight) return;
            bool enable = (_swBypassRu.IsChecked == true);
            _bypassRuInFlight = true;
            _swBypassRu.IsEnabled = false;
            string apiPath = enable ? "/config/bypass_ru/on" : "/config/bypass_ru/off";
            Task.Factory.StartNew(delegate()
            {
                return CallDaemonApi("POST", apiPath, null, 20000);
            }).ContinueWith(delegate(Task<DaemonStatus> t)
            {
                this.Dispatcher.BeginInvoke(new Action(delegate()
                {
                    _bypassRuInFlight = false;
                    _swBypassRu.IsEnabled = true;
                    if (_allowClose) return;
                    DaemonStatus st = (t.Exception == null) ? t.Result : new DaemonStatus();
                    if (st.Online)
                    {
                        _diagText.Text = enable
                            ? "Сайты РФ теперь идут напрямую (без VPN)"
                            : "Все сайты в браузерах идут через VPN";
                        _diagText.Foreground = BrushFromHex("#38BDF8");
                        if (!_actionInFlight) ApplyStatus(st);
                    }
                    else
                    {
                        _diagText.Text = "Не удалось применить настройку: служба не ответила";
                        _diagText.Foreground = BrushFromHex("#FBBF24");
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
                _diagText.Foreground = BrushFromHex("#FBBF24");
            }
            else if (_hotkeyEnabled)
            {
                _diagText.Text = "Горячая клавиша Ctrl+Alt+V включена";
                _diagText.Foreground = BrushFromHex("#4ADE80");
            }
            else
            {
                _diagText.Text = "Горячая клавиша Ctrl+Alt+V отключена";
                _diagText.Foreground = BrushFromHex("#94A3B8");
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
                bool proxyListening = IsLocalPortOpen(httpPort, 100) || IsLocalPortOpen(socksPort, 100);
                if (!proxyListening && File.Exists(StateJsonPath))
                {
                    for (int retry = 0; retry < 8 && !proxyListening; retry++)
                    {
                        Thread.Sleep(150);
                        proxyListening = IsLocalPortOpen(httpPort, 100) || IsLocalPortOpen(socksPort, 100);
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

                if (proxyListening)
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
            MainWindow win = new MainWindow(startMinimized, showEvent);
            app.SessionEnding += delegate { win.PrepareForSessionEnd(); };
            app.MainWindow = win;
            if (!startMinimized)
            {
                win.Show();
            }
            app.Run();

            if (showEvent != null) { try { showEvent.Close(); } catch { } }
            if (mutex != null) { try { mutex.ReleaseMutex(); mutex.Close(); } catch { } }
        }
    }
}
