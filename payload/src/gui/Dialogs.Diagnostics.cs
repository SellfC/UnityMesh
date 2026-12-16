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
}
