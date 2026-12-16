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
                                    finalMsg = "Серверы подписки не ответили \u2014 проверьте сеть или обновите подписку";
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
                    string rttHex = (n.RttMs <= 120) ? "#A8C4B2" : ((n.RttMs <= 250) ? "#C2A679" : "#D4A19C");
                    right.Children.Add(new TextBlock
                    {
                        Text = n.RttMs + " мс",
                        Foreground = MainWindow.BrushFromHex(rttHex),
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
}
