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
        private const string BaseDir = @"C:\Users\Public\Documents\UnityMeshVPN";
        private const string TokenPath = BaseDir + @"\auth.token";
        private const string UiSettingsPath = BaseDir + @"\ui-settings.json";
        private const string StateJsonPath = BaseDir + @"\state.json";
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
        private string _destCity = "Европа";
        private double _destLat = 50.1109;
        private double _destLon = 8.6821;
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
        private string _dispDestCity = "Европа";
        private double _dispDestLat = 50.1109;
        private double _dispDestLon = 8.6821;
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
        private string _vpnServerHost = "";
        private int _vpnServerPort = 443;
        private string _nodeLabel = "UnityMesh";
        private string _appVersion = "";
        private volatile bool _updateCheckInFlight;
        private volatile bool _silentUpdateInFlight;
        private string _lastHeroVisualState = "";
        private string _lastHeroSub = "";
        private string _lastShownDaemonError = "";
        private string _lastTrayMode = "";
        private string _lastTrayTooltip = "";
        private string _lastAppsSig = "";
        private static volatile string _cachedToken = "";
        private DaemonStatus _lastStatus;
        private int _diagSeq;
        private long _lastUpdaterLaunchTicks;
        private volatile bool _diagDialogInFlight;

        public MainWindow(bool startMinimized, EventWaitHandle showEvent)
        {
            _showEvent = showEvent;
            _lastStatus = new DaemonStatus();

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
            _mapDestLabel.Text = "Европа";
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
            _mapRouteHeader.Text = "Определяем \u2192 Европа";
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
            subsSub.Text = "Серверы VLESS / Trojan / VMess / Hy2 с автоподбором и фильтрацией РФ";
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

            // Row 3, 4 & 5: Autostart + Minimize to Tray + Global Hotkey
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
            _swAutostart.IsChecked = _cachedRegAutostart;
            _swMinToTray.IsChecked = _minimizeToTray;
            _swHotkey.IsChecked = _hotkeyEnabled;
            _updatingUi = false;

            _swFullVpn.Checked += SwFullVpn_Changed;
            _swFullVpn.Unchecked += SwFullVpn_Changed;
            _swBypassRu.Checked += SwBypassRu_Changed;
            _swBypassRu.Unchecked += SwBypassRu_Changed;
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

        private string FormatPreferredProfileShort(string pref, DaemonStatus st)
        {
            if (st != null && st.SubscriptionsCount == 0 && st.TotalNodes == 0)
            {
                return "Нет подписок \u25BE";
            }
            if (!string.IsNullOrEmpty(pref) && pref.StartsWith("sub_auto_"))
            {
                string subId = pref.Substring(9);
                if (_cachedSubs != null)
                {
                    foreach (SubscriptionItem sItem in _cachedSubs)
                    {
                        if (sItem != null && sItem.Id == subId && !string.IsNullOrWhiteSpace(sItem.Name))
                        {
                            string sName = sItem.Name.Trim();
                            if (sName.Length > 15) sName = sName.Substring(0, 14) + "\u2026";
                            return sName + " \u25BE";
                        }
                    }
                }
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
                if (_popoverHoverPill != null) _popoverHoverPill.Opacity = 0.0;
                _popoverVisible = false;
                ClearPanelGpuCache(_popoverCard);
                _popoverLayer.Visibility = Visibility.Collapsed;
                if (_popoverItemsHost != null) _popoverItemsHost.Children.Clear();
                if (!AnyVisualAnimRunning()) HookMapRendering(false);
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

            _trayChannelMenu = new WinForms.ToolStripMenuItem("Подписка / сервер");
            _trayChannelMenu.DropDown.Renderer = trayRenderer;
            _trayChannelMenu.DropDown.BackColor = trayBg;
            _trayChannelMenu.DropDown.ForeColor = trayFg;
            _trayChannelMenu.DropDown.Padding = new WinForms.Padding(3, 4, 3, 4);
            _trayDropDownFont = new System.Drawing.Font("Segoe UI", 9.2f);
            _trayChannelMenu.DropDown.Font = _trayDropDownFont;
            RebuildTrayChannelMenu();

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
    }
}
