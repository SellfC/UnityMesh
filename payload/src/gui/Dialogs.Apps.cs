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
            string detMode = MainWindow.DetectAppMode(exePath);
            if (detMode == "chromium_policy" || detMode == "chromium_lnk" || detMode == "gecko")
                return "";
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
}
