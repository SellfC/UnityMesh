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
        private void ProfileBtn_Click(object sender, RoutedEventArgs e)
        {
            if (_actionInFlight || _lastStatus == null || !_lastStatus.Online) return;
            UIElement anchor = (sender as UIElement) ?? _homeChannelBtn;
            OpenChannelPopover(anchor);
        }

        private void OpenChannelPopover(UIElement anchor)
        {
            if (_popoverItemsHost == null || _lastStatus == null) return;
            if (_popoverVisible)
            {
                ClosePopover(false);
            }
            _popoverItemsHost.Children.Clear();
            bool opensUpward = (anchor != _homeChannelBtn);

            string curPref = string.IsNullOrEmpty(_lastStatus.PreferredProfile) ? "auto" : _lastStatus.PreferredProfile;
            if (_cachedSubs != null && _cachedSubs.Count > 0)
            {
                bool isAllAuto = (curPref == "auto");
                _popoverItemsHost.Children.Add(CreatePopoverMenuRow(
                    isAllAuto ? "\u2713" : "\u2605",
                    "Авто (все подписки)",
                    "Лучший",
                    isAllAuto ? "#A8C4B2" : "#DEDAD2",
                    isAllAuto,
                    delegate
                    {
                        RunActionPost("/config/profile", "{\"profile\":\"auto\"}", "Автоподбор...", "Подбираем самый быстрый сервер из подписок...");
                    }));

                if (_lastStatus != null && _lastStatus.VpnEnabled && _lastStatus.TotalNodes > 1)
                {
                    _popoverItemsHost.Children.Add(CreatePopoverMenuRow(
                        "\u21BB",
                        "Подобрать другой быстрый",
                        "Авто",
                        "#DEDAD2",
                        false,
                        delegate
                        {
                            RunActionPost("/config/reselect", "{\"exclude_current\":true}", "Переподбор...", "Ищем другой быстрый и стабильный сервер...");
                        }));
                }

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
            else
            {
                _popoverItemsHost.Children.Add(CreatePopoverMenuRow(
                    "+",
                    "Нет серверов \u2014 добавьте подписку",
                    "Настроить",
                    "#D8C3A0",
                    false,
                    delegate
                    {
                        SubsBtn_Click(this, new RoutedEventArgs());
                    }));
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
                    RebuildTrayChannelMenu();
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
                RebuildTrayChannelMenu();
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
            if (st.FullVpn && st.VpnEnabled && (app.Mode == "chromium_policy" || app.Mode == "gecko" || app.Mode == "chromium_lnk"))
            {
                return "Full VPN TUN \u2022 AI напрямую";
            }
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
                            bool isRunningBrowser = false;
                            if (added != null && (added.Mode == "chromium_policy" || added.Mode == "gecko" || added.Mode == "chromium_lnk"))
                            {
                                try
                                {
                                    string bProcName = System.IO.Path.GetFileNameWithoutExtension(added.Exe ?? "");
                                    if (!string.IsNullOrEmpty(bProcName))
                                    {
                                        Process[] running = Process.GetProcessesByName(bProcName);
                                        isRunningBrowser = (running.Length > 0);
                                        foreach (Process rp in running) { try { rp.Dispose(); } catch { } }
                                    }
                                }
                                catch { }
                            }
                            if (added != null && (added.Mode == "chromium_policy" || added.Mode == "gecko") && added.Port > 0)
                            {
                                if (added.Mode == "gecko")
                                {
                                    TryConfigureGeckoUserJs(added.Exe, added.Port, !st.FullVpn);
                                }
                                if (st.FullVpn)
                                {
                                    _diagText.Text = added.Name + " добавлен — Full VPN TUN активен, AI-сервисы идут напрямую";
                                    _diagText.Foreground = BrushFromHex("#A8C4B2");
                                }
                                else if (isRunningBrowser)
                                {
                                    _diagText.Text = added.Name + " добавлен (:" + added.Port + ") — перезапустите браузер (или ? \u2192 Починить) для применения политики";
                                    _diagText.Foreground = BrushFromHex("#C2A679");
                                }
                                else
                                {
                                    _diagText.Text = added.Name + " добавлен и настроен автоматически (:" + added.Port + ")";
                                    _diagText.Foreground = BrushFromHex("#A8C4B2");
                                }
                            }
                            else if (added != null)
                            {
                                if (isRunningBrowser)
                                {
                                    _diagText.Text = added.Name + " добавлен (:" + added.Port + ") — закройте все окна и запустите заново";
                                    _diagText.Foreground = BrushFromHex("#C2A679");
                                }
                                else
                                {
                                    _diagText.Text = added.Name + " добавлен и настроен автоматически (:" + added.Port + ")";
                                    _diagText.Foreground = BrushFromHex("#A8C4B2");
                                }
                            }
                            else
                            {
                                _diagText.Foreground = BrushFromHex("#A8C4B2");
                            }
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

        private static void LaunchAppProcess(string exePath, string mode, int port, int httpPort, bool fullVpn)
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
                string noProxyVal = BuildNoProxyEnvValue();
                psi.EnvironmentVariables["NO_PROXY"] = noProxyVal;
                psi.EnvironmentVariables["no_proxy"] = noProxyVal;
            }
            else if (!fullVpn && (mode == "chromium" || mode == "chromium_lnk") && port > 0)
            {
                psi.UseShellExecute = false;
                psi.Arguments = "--proxy-pac-url=\"http://127.0.0.1:10810/pac/" + port + ".pac\" --force-webrtc-ip-handling-policy=disable_non_proxied_udp";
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

                bool isFullVpnNow = (_lastStatus != null && _lastStatus.FullVpn);
                LaunchAppProcess(app.Exe, app.Mode, app.Port, app.HttpPort, isFullVpnNow);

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
            string appExe = app.Exe ?? "";
            string appMode = app.Mode ?? "";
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
                            TryGracefulCloseBrowserSession1(appExe, appMode);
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
                                    LaunchAppProcess(fix.Exe, fix.Mode, fix.Port, fix.HttpPort, fix.FullVpn);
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

        internal static bool ShouldGracefulCloseBeforeAutoFix(string mode)
        {
            return mode == "chromium_policy" || mode == "gecko" || mode == "chromium_lnk";
        }

        internal static bool ShouldGracefulCloseTarget(string mode, string exePath)
        {
            if (!ShouldGracefulCloseBeforeAutoFix(mode)) return false;
            if (string.IsNullOrWhiteSpace(exePath)) return false;
            string clean = exePath.Trim().Trim('"');
            try
            {
                return System.IO.Path.IsPathRooted(clean) && File.Exists(clean);
            }
            catch
            {
                return false;
            }
        }

        private static void TryGracefulCloseBrowserSession1(string exePath, string mode)
        {
            if (!ShouldGracefulCloseTarget(mode, exePath)) return;
            string procName = "";
            try { procName = System.IO.Path.GetFileNameWithoutExtension(exePath.Trim().Trim('"')); } catch { }
            if (string.IsNullOrWhiteSpace(procName)) return;

            string normTarget = exePath.Trim().Trim('"');
            bool sentClose = false;
            try
            {
                Process[] procs = Process.GetProcessesByName(procName);
                try
                {
                    foreach (Process p in procs)
                    {
                        try
                        {
                            if (p.HasExited || p.MainWindowHandle == IntPtr.Zero) continue;
                            bool pathOk = true;
                            try
                            {
                                string pPath = p.MainModule != null ? p.MainModule.FileName : "";
                                if (!string.IsNullOrEmpty(pPath) && normTarget.Contains("\\"))
                                {
                                    pathOk = string.Equals(pPath, normTarget, StringComparison.OrdinalIgnoreCase);
                                }
                            }
                            catch { }
                            if (pathOk && p.CloseMainWindow())
                            {
                                sentClose = true;
                            }
                        }
                        catch { }
                    }
                }
                finally
                {
                    foreach (Process p in procs) { try { p.Dispose(); } catch { } }
                }

                if (sentClose)
                {
                    DateTime deadline = DateTime.UtcNow.AddMilliseconds(1500);
                    while (DateTime.UtcNow < deadline)
                    {
                        Process[] rem = Process.GetProcessesByName(procName);
                        int remCount = rem.Length;
                        foreach (Process rp in rem) { try { rp.Dispose(); } catch { } }
                        if (remCount == 0) break;
                        Thread.Sleep(100);
                    }
                }
            }
            catch { }
        }

        private static readonly string[] AiBypassDomains = new string[]
        {
            "gemini.google.com", "gemini.google", "gemini.gstatic.com", "geminiweb-pa.clients6.google.com",
            "bard.google.com", "robinfrontend-pa.googleapis.com", "proactivebackend-pa.googleapis.com",
            "aistudio.google.com", "ai.studio", "makersuite.google.com", "alkalimakersuite-pa.clients6.google.com",
            "alkalimakersuite-pa.googleapis.com", "alkalicore-pa.clients6.google.com", "generativelanguage.googleapis.com", "ai.google.dev",
            "chatgpt.com", "openai.com", "oaistatic.com", "oaiusercontent.com",
            "chatgpt.livekit.cloud", "openaimerge.com", "openai-api.arkoselabs.com", "chat.com", "sora.com", "oaistatsig.com",
            "claude.ai", "claude.com", "claude.app", "clau.de", "claude.site",
            "anthropic.com", "claudeusercontent.com", "claudemcpcontent.com",
            "notebooklm.google.com", "notebooklm.google", "notebook.google.com", "notebook.google",
            "notebooklm-pa.googleapis.com", "notebooklm-pa.clients6.google.com",
            "flow.google.com", "flow.google", "labs.google", "labs.google.com",
            "aisandbox-pa.googleapis.com", "aisandbox-pa.clients6.google.com", "aisandbox-pa-webchannel.clients6.google.com",
            "flowmusic.app", "flowmusic.google", "producer.ai"
        };

        private static string BuildGeckoNoProxiesOn()
        {
            StringBuilder sb = new StringBuilder("localhost, 127.0.0.1, 127.0.0.0/8, 192.168.0.0/16, 10.0.0.0/8, 172.16.0.0/12");
            for (int i = 0; i < AiBypassDomains.Length; i++)
            {
                sb.Append(", ").Append(AiBypassDomains[i]).Append(", .").Append(AiBypassDomains[i]);
            }
            return sb.ToString();
        }

        internal static string BuildNoProxyEnvValue()
        {
            StringBuilder sb = new StringBuilder("localhost,127.0.0.1,127.0.0.0/8,::1,[::1],192.168.0.0/16,10.0.0.0/8,172.16.0.0/12");
            for (int i = 0; i < AiBypassDomains.Length; i++)
            {
                sb.Append(',').Append(AiBypassDomains[i]).Append(",.").Append(AiBypassDomains[i]);
            }
            return sb.ToString();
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
                    string cleaned = Regex.Replace(existing, @"(?s)(\r?\n)?// --- UnityMeshVPN Start ---.*?// --- UnityMeshVPN End ---(\r?\n)?", delegate(Match m)
                    {
                        if (m.Groups[1].Success && m.Groups[2].Success) return m.Groups[1].Value;
                        if (!m.Groups[1].Success && m.Groups[2].Success && m.Index > 0 && (m.Index + m.Length) < existing.Length) return m.Groups[2].Value;
                        return "";
                    });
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
                        block.Append("user_pref(\"network.proxy.no_proxies_on\", \"" + BuildGeckoNoProxiesOn() + "\");\r\n");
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
    }
}
