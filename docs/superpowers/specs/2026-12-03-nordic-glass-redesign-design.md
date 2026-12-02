# UnityMesh VPN — Nordic Glass Redesign (`v2.0.0`)

**Date:** 2026-12-03  
**Target File:** `payload/src/UnityMeshVPN.cs` → `payload/UnityMeshVPN.exe`  
**Chosen Direction:** Concept #2 (**Nordic Glass**) + Approach 1 (**Pure Lightweight Gradient Glass**)

---

## 1. Intent, Goals, Non-Goals & Anti-Goals

### Why
The current UI (`v1.9.0`) relies on flat matte dark panels, a round legacy power button, and CPU/GPU-heavy `DropShadowEffect` shaders on translucent WPF windows. The user selected **Nordic Glass** from five interactive design concepts and requested **Approach 1 (Pure Lightweight Gradient Glass)**: modern frosted glass depth, tactile controls, smooth event-driven animations, and near-zero background CPU/GPU/RAM usage.

### Goals
1. **Visual Transformation (Nordic Glass):** Replace flat `#0B0F19` panels and the circular `#22C55E` power button with deep slate-indigo translucent layers, subtle 1px top specular highlights, dynamic top ambient aurora glow, a tactile full-width hero pill slider toggle, rounded pill segmented tabs, and a compact 3-column metrics strip (`ВРЕМЯ` | `СКОРОСТЬ` | `ТРАФИК`).
2. **Near-Zero Resource Footprint:** Keep idle CPU at ~0%, idle GPU at 0%, and working-set RAM minimal (~20–25 MB) by eliminating all WPF bitmap shader effects (`DropShadowEffect`, `BlurEffect`), freezing static brushes/gradients/geometries, and suspending visual updates/timers appropriately when minimized to tray.
3. **Smooth Event-Driven Animations:** Add crisp, responsive WPF storyboard/transform animations (pill slider thumb glide, aurora color shifts, sliding tab indicator, tab content cross-fade + subtle slide, toggle switch thumb glide, button hover/press feedback, progress bar smoothing, tray restore fade-in) strictly bounded in duration and frame-rate-capped when repeating during transitions.
4. **100% Feature Parity with `v1.9.0`:** Preserve every single existing workflow, API call, telemetry readout, dialog preset, tray behavior, hotkey, silent updater, and UI string (including the bottom Settings note).

### Non-Goals
- No changes to `vpn-daemon.ps1`, `xray`, `sing-box`, NRPT/DNS rules, routing profiles, or the local daemon HTTP API (`127.0.0.1:10815`).
- No changes to `update-from-github.ps1` or `UnityMeshVPN-OnlineInstall*.bat`.
- No addition of external NuGet dependencies or Chromium/WebView2 shells; `payload/UnityMeshVPN.exe` stays a single self-contained `.NET Framework 4.x` WPF binary compiled via `csc.exe`.

### Anti-Goals (Strictly Forbidden)
- **Zero `DropShadowEffect` or `BlurEffect` anywhere** in `MainWindow` or child dialogs (`AllowsTransparency=true` + pixel shaders trigger slow software/render-target passes on every dirty frame).
- **Zero OS DWM Acrylic/Mica calls** (`SetWindowCompositionAttribute`), which cause frame drag lag on Windows 10 and look inconsistent across Windows 10/11 builds.
- **Zero infinite animations while idle or hidden in tray.**
- **Zero per-tick heap allocations of brushes/gradients** inside `ApplyStatus` or `DispatcherTimer` ticks.

---

## 2. Approach 1 Architecture: Pure Lightweight Gradient Glass

Instead of OS composition blur or WPF shader effects, glass depth is built using pre-frozen layered WPF surfaces inside `AllowsTransparency="True"` rounded borders:

| Layer | Technique | Cost | OS Consistency |
| :--- | :--- | :--- | :--- |
| Outer depth framing | Dual 1px crisp borders (`#2A3752` outer rim + `#18FFFFFF` top specular highlight) instead of `DropShadowEffect` | Zero shader pass | Identical Win10 & Win11 |
| Window canvas | Frozen `LinearGradientBrush` (`#0E1320` → `#0A0F1A`) inside `CornerRadius="22"` | Single cached fill | Identical Win10 & Win11 |
| Ambient aurora glow | `Border` at top (`Height="170"`, `IsHitTestVisible="False"`, `ClipToBounds="True"`) filled with a dedicated `RadialGradientBrush` whose stop colors animate only on VPN state changes | Animates for 280ms on state transition, 0% when settled | Identical Win10 & Win11 |
| Glass cards & pills | Frozen translucent/semi-translucent `LinearGradientBrush` / `SolidColorBrush` with `1px` top/full glass strokes (`#16FFFFFF` / `#10FFFFFF`) | Hardware-cached primitive | Identical Win10 & Win11 |
| Smooth interactive motion | GPU/composition-friendly `TranslateTransform`, `ScaleTransform`, `Opacity`, and dedicated non-frozen `SolidColorBrush`/`GradientStop` targets | Finite 140–280ms transitions | Smooth 60Hz transitions, 0Hz idle |

**Tradeoff vs. Approach 2 (Native Windows 11 Mica/Acrylic):** Approach 2 provides true desktop-behind-window blur on Windows 11 22H2+, but introduces Windows 10 incompatibility, DWM drag stutter, and dynamic backdrop redraw overhead. Approach 1 delivers crisp translucent Nordic Glass layering across all Windows 10/11 machines with deterministic memory and near-zero CPU/GPU overhead.

---

## 3. Nordic Glass Visual Token System

### Window Geometry
- **Dimensions:** `Width = 390`, `Height = 560` (`SizeToContent.Manual`, `ResizeMode.CanMinimize`, `WindowStyle.None`, `AllowsTransparency = true`).
- **Outer Margin:** `outerMargin.Padding = new Thickness(4)` (reduced from `10` because `DropShadowEffect` bleed is removed, giving slightly more breathable interior space while preserving rounded clip margins).
- **Root Card:** `CornerRadius = new CornerRadius(22)`, `BorderThickness = new Thickness(1)`, `BorderBrush = #2A3752`, background `LinearGradientBrush` from `#0E1320` (top-left) to `#090D16` (bottom-right), `ClipToBounds = true`.
- **Top Specular Rim:** 1px overlay `Border` pinned across top inside `rootCard` (`Height = 1`, `VerticalAlignment = Top`, horizontal gradient `#00FFFFFF` → `#38FFFFFF` → `#00FFFFFF`, `IsHitTestVisible = false`) to catch light on the rounded glass top edge.

### Color Palette & Surface Tokens

| Token Role | Value / Gradient | Notes |
| :--- | :--- | :--- |
| Canvas Base | `#0E1320` → `#090D16` (`LinearGradientBrush`, frozen) | Deep Nordic midnight indigo |
| Glass Card Fill | `#99141C2E` (`#141C2E` @ 60% over canvas, or solid `#131B2D`) | Pre-frozen translucent slate-blue |
| Glass Card Border | `#1EFFFFFF` top sheen / `#22304C` edge | Crisp hairline rim |
| Glass Interactive Pill | `#182236` (hover `#202D47`, pressed `#141C2C`) | Buttons, badges, dropdown triggers |
| Tab Track Background | `#101726` with `#1E2940` border (`CornerRadius = 13`) | Container for segmented tabs |
| Active Tab Pill | `#1F2C45` with `#3B527A` border (`CornerRadius = 10`) | Slides horizontally behind active tab |
| Text Primary | `#F8FAFC` | Titles, main metric values |
| Text Secondary | `#CBD5E1` | Setting titles, secondary buttons |
| Text Muted | `#7D8CA6` | Subtitles, column headers, footer |
| Text Dim | `#64748B` | Disabled/offline dash states |
| Divider | `#19FFFFFF` (`1px` height) | Subtle glass separator inside cards |
| Connected Emerald | `#10B981` / `#34D399` / track `#0F382E` / rim `#22C55E` | Connected aurora, slider ON, active ping (`<= 120ms`) |
| Transition / Warn Amber | `#F59E0B` / `#FBBF24` / track `#382611` / rim `#D97706` | Connecting/disconnecting, daemon offline, high ping |
| Off / Neutral Slate | `#64748B` / `#94A3B8` / track `#1A2234` / rim `#334155` | Disconnected aurora, slider OFF |
| Accent Sky Blue | `#38BDF8` / `#7DD3FC` | Version pill, active traffic speed, `+ Добавить`, play icon |
| Danger Crimson | `#7F1D1D` border / `#2B141A` bg / `#FCA5A5` text | `Удалить VPN` & remove row button |

### Dynamic Top Ambient Aurora
Inside `rootCard`, behind `rootGrid` (first child in an outer `Grid` inside `rootCard`):
- `Border` (`Height = 175`, `VerticalAlignment = Top`, `HorizontalAlignment = Stretch`, `IsHitTestVisible = false`).
- Background: a single `RadialGradientBrush` (`Center = (0.5, -0.05)`, `GradientOrigin = (0.5, -0.05)`, `RadiusX = 0.85`, `RadiusY = 0.85`) with 3 stops:
  - Stop 0 (`Offset = 0.0`): `_auroraStop0` (animated color)
  - Stop 1 (`Offset = 0.55`): `_auroraStop1` (animated color)
  - Stop 2 (`Offset = 1.0`): `#000E1320` (transparent)
- Target stop colors by state (transitioned over `280ms` `CubicEase`):
  - **Connected (`"on"`):** `#4210B981` → `#1806B6D4`
  - **Connecting / Transitioning / Service Offline (`"transition"` / `"offline"`):** `#3CF59E0B` → `#14D97706`
  - **Disconnected (`"off"`):** `#2464748B` → `#0A334155`

---

## 4. Screen-by-Screen Layout & Component Mapping

All existing internal field bindings and handler contracts remain intact so telemetry, daemon API calls, tray synchronization, and settings persistence work seamlessly.

### Chrome, Header & Navigation (Shared across all tabs)
1. **Title Bar (`Row 0`, draggable via `DragMove()`):**
   - Left group: state-tinted shield icon (`WpfPath`), `UnityMesh` title (`14px SemiBold #F8FAFC`), clickable `_verBadge` pill (`#14243B` bg, `#264166` border, `v2.0.0` text in `#38BDF8`; clicking when update available calls `LaunchUpdater()`).
   - Right group: circular/pill glass window controls (`28x24`, `CornerRadius = 9`) for Minimize (`—`) and Close (`✕`).
2. **Segmented Pill Tab Bar (`Row 1`):**
   - Rounded capsule container (`CornerRadius = 13`, `Padding = 3`, `#101726` fill, `#1E2940` border).
   - Equal 3-column grid (`1*` | `1.18*` | `1*`) with a **sliding indicator `Border`** (`_tabIndicator`, `CornerRadius = 10`, `#1E2A42` fill, `#33486E` border, `RenderTransform = TranslateTransform`) that glides smoothly to the selected column's X offset (`180ms CubicEase`), sitting cleanly behind transparent-background tab buttons (`Главная`, `Программы` / `Программы (N)`, `Настройки`).
3. **Top Status Banners (`Row 2`):**
   - `_daemonBanner`: Frosted amber glass pill (`#2A1C10`, `#B45309` rim, `CornerRadius = 12`) with `"Служба не запущена"` and `"Запустить (UAC)"` pill button.
   - `_updateProgressCard`: Frosted sky glass card (`#102136`, `#24476B` rim, `CornerRadius = 12`) with `_updateProgressText` and a rounded custom-templated `_updateProgressBar` (`Height = 5`, rounded track & emerald-to-cyan gradient fill with smooth animated width/value transitions).
4. **Shared Footer (`Row 4`):**
   - Hairline `#19FFFFFF` divider (`Margin = 0,8,0,6`) + `_diagText` (`10.6px #7D8CA6`, ellipsis-trimmed).

---

### Tab 0: `Главная` (`_tabHomePanel`)

Vertical stack (`Row 0: Star` for Hero Card, `Row 1: Auto` for Metrics Strip, `Row 2: Auto` for Quick Controls, `Row 3: Auto` for Primary Action Row):

1. **Hero Location & Tactile Pill Slider Card:**
   - Frosted glass card (`CornerRadius = 18`, `Padding = 16,14,16,14`, glass gradient fill + `#243450` rim, `VerticalAlignment = Center`).
   - **Top Header Row (Grid 2 columns):**
     - Left: Horizontal status cluster: `8x8` status indicator `Ellipse` (`_heroStatusDot`, muted/emerald/amber; smoothly pulses opacity **only** while `_actionInFlight`) + `_statusTitle` (`17px SemiBold`: `"Подключено"`, `"Отключено"`, `"Подключение..."`, `"Служба не запущена"`).
     - Right: Compact frosted **Ping Pill Badge** (`CornerRadius = 10`, `Padding = 8,3,8,3`, `#162033` bg) containing `_pingText` (`"—"`, `"71 мс"`, `"..."`, colored emerald `#34D399` when `<= 120ms`, amber `#FBBF24` when `> 120ms`).
   - **Location / Profile Subtitle Line:**
     - `_statusSub` (`11.6px #94A3B8`, `Margin = 0,4,0,14`, `TextTrimming = CharacterEllipsis`, `ToolTip = _vpnServerHost`), e.g. `"Финляндия • XHTTP Reality"` or `"Xray и Sing-Box остановлены • нет конфликтов с др. VPN"`.
   - **Full-Width Tactile Pill Slider Toggle (replaces the old 96x96 round `_powerButton` / `_powerGlowBorder`):**
     - Clickable `WpfButton` (`_powerButton`, `Height = 48`, `HorizontalAlignment = Stretch`, `Cursor = Hand`, `Click += PowerButton_Click`).
     - Custom `ControlTemplate` containing:
       - **Track `Border`** (`_sliderTrack`, `CornerRadius = 24`, `Height = 48`, animated `Background` and `BorderBrush` via dedicated mutable `SolidColorBrush`es):
         - **OFF:** bg `#1A2234`, border `#334155`
         - **Transitioning / Service Offline:** bg `#362410`, border `#D97706`
         - **ON:** bg `#113B2B`, border `#22C55E`
       - **Centered Direction/Action Label** (`_sliderActionText`, `12.5px SemiBold`, centered cleanly inside the track with generous clearance from the thumb):
         - **OFF:** `"Включить VPN"` (`#CBD5E1`)
         - **Transitioning:** `"Подключение..."` / `"Отключение..."` (`#FDE68A`)
         - **Service Offline:** `"Служба недоступна"` (`#FBBF24`)
         - **ON:** `"VPN активен • Выключить"` (`#A7F3D0`)
       - **Sliding Circular Thumb `Border`** (`_sliderThumb`, `Width = 40`, `Height = 40`, `CornerRadius = 20`, `HorizontalAlignment = Left`, `Margin = 4,0,4,0`, `RenderTransform = TranslateTransform` + hover scale):
         - Carries `_powerIconPath` (`20x20` centered power glyph stroked `#94A3B8` off / `#FBBF24` transition / `#FFFFFF` or `#064E3B` on).
         - Position (`TranslateTransform.X`, computed dynamically from actual rendered track width `_sliderTrack.ActualWidth - 48`, defaulting cleanly before layout based on card width):
           - **OFF:** `X = 0` (left)
           - **Transitioning:** centered (`X = (trackWidth - 48) / 2`)
           - **ON:** `X = trackWidth - 48` (right edge, with `SizeChanged` listener keeping X aligned if width initializes after load)
         - Smoothly glides (`260ms CubicEase Out`) on every state change!

2. **3-Column Glass Telemetry Strip:**
   - 3 equal columns (`GridLength(1, Star)` separated by `7px` gaps), each a glass card (`CornerRadius = 13`, `Padding = 8,8,8,8`, centered content):
     - **Card 1 (`ВРЕМЯ`):** Label `ВРЕМЯ` (`9px SemiBold #7D8CA6`), value `_uptimeText` (`13.5px SemiBold`: `"00:14:32"` / `"Остановлен"` / `"Нет связи"`).
     - **Card 2 (`СКОРОСТЬ`):** Label `СКОРОСТЬ` (`9px SemiBold #7D8CA6`), compact two-datum value `_trafficSpeedText` formatted cleanly to fit narrow column without truncation (e.g. `"↓ 1.2 Мб/с"` + compact subline or `"↓0 • ↑0"` when idle, keeping exact `UpdateTrafficDisplay` live rate formatting in short units `"↓ 1.2 М/с\n↑ 180 К/с"` or single-line compact `FontSize = 11.2` + full `↓ ... • ↑ ...` tooltip on hover so both RX and TX live speeds remain readable at a glance!). *Decision:* Use two ultra-clean compact lines inside `_trafficSpeedText` (or `_trafficDownText` + `_trafficUpText` / newline in `_trafficSpeedText` with `TextAlignment = Center`, e.g. `"↓ 1.2 Мбит/с\n↑ 145 Кбит/с"`, `FontSize = 10.8`, `LineHeight = 13`) — guarantees zero horizontal clipping of both RX and TX speeds at `390px` window width!
     - **Card 3 (`ТРАФИК`):** Label `ТРАФИК` (`9px SemiBold #7D8CA6`), value `_trafficTotalText` (`13.5px SemiBold`: `"0 МБ"`, `"142.8 МБ"`, `"1.24 ГБ"`).

3. **Quick Controls Glass Card:**
   - Frosted glass card (`CornerRadius = 14`, `Padding = 12,3,12,3`).
   - Row 1: `"Игры напрямую"` + `_gamesBadge` pill (`Напрямую • Ethernet` / `Нет маршрута` / `Маршрут: ...`).
   - `1px` `#19FFFFFF` divider.
   - Row 2: `"Сайты РФ напрямую"` + animated `_swBypassRu` pill toggle switch (`42x22`).

4. **Primary Action Row:**
   - 2 equal columns (`8px` gap):
     - `_diagBtn`: `"Проверить IP"` (frosted glass pill button, `CornerRadius = 12`).
     - `_reconnectBtn`: `"Переподключить"` (frosted glass pill button, `CornerRadius = 12`).

---

### Tab 1: `Программы` (`_tabAppsPanel`)

- **Header:** `"Через VPN"` + rounded count pill (`0 вкл.`) on left; `"↻ Найти"` and sky-tinted `"+ Добавить"` frosted pill buttons on right.
- **Apps List Glass Card:** Frosted glass card (`CornerRadius = 15`, `Padding = 10,6,6,6`) hosting `ScrollViewer` with a custom slim Nordic Glass scrollbar style (`Width = 5`, rounded `#2E3D5C` thumb on transparent track, no bulky Windows gray scrollbar).
- **App Rows (`RebuildAppsList`):**
  - `8x8` status dot (emerald `#34D399` when active, amber `#FBBF24` when Mini-TUN starting, slate `#475569` when disabled).
  - App name + mode/port subtitle (`FormatAppSubtitle` unchanged).
  - Action cluster: `▶` (launch non-browser custom apps), `?` (`AppDiagDialog`), animated toggle switch (`_switchTemplate`), `✕` (delete non-builtin).

---

### Tab 2: `Настройки` (`_tabSettingsPanel`)

Sized to fit cleanly within the `560px` window height without clipping or awkward scrolling:
- **Settings Glass Card (`CornerRadius = 14`, compact vertical rhythm):**
  1. `"Канал подключения"` (`"Авто или закреплённый режим"`) + `_profileBtn` pill (`Авто ▾`) → opens custom-styled Nordic Glass `ContextMenu` (rounded dark glass popup template, hover highlight, emerald checkmark).
  2. `"Исключения доменов"` (`"Свои сайты напрямую или через VPN"`) + `_domainsBtn` pill (`Настроить` / `Настроить (N)`).
  3. `"Автозагрузка с Windows"` (`"Старт в трей и VPN при входе"`) + animated `_swAutostart`.
  4. `"Сворачивать в трей"` (`"Оставлять иконку рядом с часами"`) + animated `_swMinToTray`.
  5. `"Горячая клавиша"` (`"Ctrl+Alt+V — вкл/выкл VPN"`) + animated `_swHotkey`.
- **Tools 2x3 Glass Card (`CornerRadius = 14`):**
  - Header `"Инструменты"` + 2x3 grid of compact glass pills (`CornerRadius = 10`):
    - `"Прокси :10813"` | `"Скопировать отчёт"`
    - `"Открыть логи"` | `"Обновить"`
    - `"Починить службу"` | `"Удалить VPN"` (danger-tinted `#2B141A` / `#7F1D1D` border / `#FCA5A5` text)
- **Bottom Note (Preserved Verbatim):**
  - `"Арина иди нахуй"` centered cleanly beneath `toolsCard`, verified to remain comfortably above the shared footer divider within `Height = 560`.

---

### Secondary Dialogs & Menus (Unified Nordic Glass Styling)

All 3 modal windows and the channel context menu adopt the exact Nordic Glass tokens and **remove all `DropShadowEffect`s**:
1. **`AddAppDialog`:** `CornerRadius = 18`, `#0E1320` → `#090D16` gradient background, `#2A3752` rim + 1px top sheen, frosted input boxes (`#11192B`, `#25334F` border, `#38BDF8` focus border), dark-styled `ComboBox` toggle/dropdown, Nordic Glass `"Найти .exe"` / `"Обзор..."` and `"Добавить"` emerald accent button, subtle glass hint pill for `DetectAppMode`.
2. **`DomainRulesDialog`:** Same Nordic Glass dialog frame, target toggle pills (`→ Через VPN` / `→ Напрямую`), all **5 quick presets preserved** (`YouTube`, `Discord`, `AI`, `Стриминг`, `Игры`) styled as sleek frosted preset pills with sky/emerald active tinting, frosted multi-line text boxes (`_directBox`, `_proxyBox`), `"Сохранить"` emerald CTA.
3. **`AppDiagDialog`:** Same Nordic Glass dialog frame, frosted status pill badge, 4 compact glass telemetry tiles (`Процессы`, `Прокси`, `Mini-TUN`, `Напрямую`), frosted buttons (`Авто-исправление`, `Обновить`, `Закрыть`).
4. **Channel `ContextMenu` (`ProfileBtn_Click`):** Custom `ControlTemplate` on `ContextMenu` and `MenuItem` (`CornerRadius = 12`, `#121A2B` bg, `#2B3B59` border, smooth hover pill highlight `#1F2C45`, zero Win32 white border/margin artifacts).

---

## 5. Performance Architecture & Resource Budget

| Mechanism | Design Rule in `v2.0.0` |
| :--- | :--- |
| **Pixel Shaders (`DropShadowEffect`, `BlurEffect`)** | **Zero instances.** All 6 existing `DropShadowEffect` objects (`AddAppDialog`, `DomainRulesDialog`, `AppDiagDialog`, `rootCard`, `_greenGlow`, `_amberGlow`) are removed completely. |
| **Brush & Geometry Freezing** | Extend `BrushFromHex` (always `.Freeze()`). All new static `LinearGradientBrush`, `RadialGradientBrush`, and `Geometry` objects call `.Freeze()` immediately after creation. |
| **Mutable Animated Surfaces** | Only 4 small brush objects stay unfrozen for smooth `ColorAnimation`: `_auroraStop0`, `_auroraStop1` (stops inside `_auroraBrush`), `_sliderTrackBgBrush`, `_sliderTrackBorderBrush` (plus `_sliderThumbBgBrush` / `_statusTitle` static frozen swaps). |
| **No Idle Animations** | All interactive transitions (slider glide, aurora shift, tab pill slide, tab fade, switch glide, button hover/press) are **finite one-shot storyboards/animations** (`140–280ms`) that auto-stop upon completion. |
| **Transition Pulse Gating** | The single repeating animation (`_heroStatusDot` opacity pulse during `"Подключение..."` / `"Отключение..."` at `30 FPS`, `650ms AutoReverse`) runs **strictly when `_actionInFlight && IsWindowActivelyShown()`**, and is explicitly stopped (`BeginAnimation(OpacityProperty, null)`) on settle (`ApplyStatus`) or when minimized/hidden to tray. |
| **Poll Cadence & Tray Sleep** | Preserve `PollVisibleMs` vs `PollHiddenMs` gating via `UpdatePollCadence`, skipping UI metric/traffic updates when `!IsWindowActivelyShown()`. |
| **Target Footprint** | ~0% idle CPU, 0% idle GPU, ~20–25 MB Working Set RAM (typical idle), instant tray wake-up with zero frame stutter. |

---

## 6. Animation Catalog (Exact Specifications)

| Element | Trigger | Property / Transform | Duration & Easing | Notes |
| :--- | :--- | :--- | :--- | :--- |
| **Hero Pill Slider Thumb** | VPN state changes (`off` / `transition` / `on`) | `_sliderThumbTranslate.X` | `260ms`, `CubicEase` (`EaseOut`) | Left (`0`), center (mid), or right (`trackWidth - 48`). |
| **Slider Track & Border** | VPN state changes | `_sliderTrackBgBrush.Color`, `_sliderTrackBorderBrush.Color` | `260ms`, `CubicEase` (`EaseOut`) | Smooth emerald ↔ amber ↔ slate tinting. |
| **Top Ambient Aurora** | VPN state changes | `_auroraStop0.Color`, `_auroraStop1.Color` | `280ms`, `CubicEase` (`EaseOut`) | Subtle wash across top glass header. |
| **Hero Status Dot Pulse** | `_actionInFlight && IsWindowActivelyShown()` | `_heroStatusDot.Opacity` (`1.0` → `0.35`) | `650ms AutoReverse`, `Forever`, `Timeline.DesiredFrameRate = 30` | Stopped immediately on settle, error, hide, or minimize. |
| **Tab Indicator Pill** | `SelectTab(idx)` | `_tabIndicatorTranslate.X` & `_tabIndicator.Width` | `180ms`, `CubicEase` (`EaseOut`) | Slides seamlessly across tabs using measured tab bounds (`SizeChanged`/`LayoutUpdated` safe). |
| **Tab Panel Transition** | `SelectTab(idx)` | Incoming panel `Opacity` (`0.6` → `1.0`) & `TranslateTransform.X` (`±10` → `0`) | `180ms`, `CubicEase` (`EaseOut`) | Subtle directional slide left/right based on previous tab index vs new tab index. |
| **Toggle Switches (`CheckBox`)** | `IsChecked` `True` / `False` | `ControlTemplate.Triggers` `EnterActions`/`ExitActions`: thumb `TranslateTransform.X` (`0` ↔ `18`), track `Background.Color` | `160ms`, `CubicEase` (`EaseOut`) | Zero C# per-switch boilerplate; pure WPF template animation. |
| **Button Hover & Press** | `IsMouseOver` / `IsPressed` | Template `Background` tint + `ScaleTransform` (`1.0` ↔ `0.975`) | `140ms`, `CubicEase` (`EaseOut`) | Tactile press feel on primary, tool, and app row buttons without layout jitter. |
| **Silent Update Progress** | `OnUpdateProgress` | Smooth `DoubleAnimation` on `_updateProgressBar.Value` | `220ms`, `QuadraticEase` (`EaseOut`) | Eliminates stepped progress bar jumps. |
| **Tray Restore / Startup Reveal** | `ShowMainWindow()` | `rootCard.Opacity` (`0.0` → `1.0`) & `TranslateTransform.Y` (`8` → `0`) | `150ms`, `CubicEase` (`EaseOut`) | Crisp frosted reveal when restoring from tray; bypassed if started `--minimized`. |

---

## 7. Feature Preservation Checklist (`v1.9.0` → `v2.0.0`)

- [x] Title bar `DragMove()`, clickable `_verBadge` launching `LaunchUpdater()`, Minimize & Close-to-tray behavior.
- [x] `_daemonBanner` with `Запустить (UAC)`.
- [x] Silent in-window updater card (`_updateProgressCard` + `_updateProgressBar` + `UM_PROGRESS`/`UM_DONE`/`UM_ERROR`).
- [x] Live HTTP traffic metrics from Xray `127.0.0.1:10814/debug/vars` (`СКОРОСТЬ` RX/TX + `ТРАФИК` session total).
- [x] Ping indicator (`_pingText`) and formatted session uptime (`_uptimeText`).
- [x] Quick Controls (`Игры напрямую` route badge + `Сайты РФ напрямую` toggle).
- [x] Primary actions (`Проверить IP` + `Переподключить`).
- [x] `Программы` tab: count badge, `↻ Найти`, `+ Добавить` (`AddAppDialog`), per-app status dot, launch (`▶`), diagnose (`?` → `AppDiagDialog`), toggle switch, delete (`✕`).
- [x] `Настройки` tab: `Канал подключения` (`auto`, `hop-31280`, `xhttp-8443`), `Исключения доменов` (`DomainRulesDialog` with 5 quick presets), `Автозагрузка с Windows`, `Сворачивать в трей`, `Горячая клавиша (Ctrl+Alt+V)`, 2x3 Tools (`Прокси :10813`, `Скопировать отчёт`, `Открыть логи`, `Обновить`, `Починить службу`, `Удалить VPN`), and bottom note `"Арина иди нахуй"`.
- [x] Status-colored tray icon (`_icoOn`, `_icoOff`, `_icoWarn`), middle-click VPN toggle, dynamic ping tooltip (`<= 63` chars), `--minimized` & `--launch-proxy` CLI flags.

---

## 8. Verification Plan (For Implementation Phase)

1. **Static Shader & Hygiene Audit:** Grep `payload/src/UnityMeshVPN.cs` to confirm `0` occurrences of `DropShadowEffect` and `BlurEffect`, and verify frozen brushes/geometries on static visual elements.
2. **Release Build Check:** Compile `payload/UnityMeshVPN.exe` with `.NET Framework 4.x` `csc.exe /optimize+` → exit code `0`, zero errors or new warnings.
3. **CLI Flag Sanity Check:** Run `UnityMeshVPN.exe --launch-proxy` and confirm clean `ExitCode = 0`.
4. **Live UI & Animation Smoke Check (if interactive desktop available):** Launch compiled `payload/UnityMeshVPN.exe`, switch tabs, toggle hero VPN state / tray hide-show / dialogs, verify zero visual clipping inside `390x560` (especially `"Арина иди нахуй"` and 2-line speed display), verify idle CPU drops to ~0% after animations settle (~300ms), and check working-set memory footprint.
5. **Version & Docs Sync:** Bump `payload/version.txt` to `2.0.0` (UTF-8 without BOM) and update `README.md` to reflect `v2.0.0` (only when implementing; do not commit/push until user says `"выкладывай"`).
