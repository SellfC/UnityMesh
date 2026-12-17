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
        public int TotalNodes;
        public string LastErrorCode = "";
        public string LastErrorDetail = "";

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

    public class AppAutoFixResult
    {
        public bool Ok;
        public bool Relaunch;
        public bool FullVpn;
        public string Exe = "";
        public string Mode = "";
        public int Port;
        public int HttpPort;
        public int Killed;
        public string Message = "";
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
}
