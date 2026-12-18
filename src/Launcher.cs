using System;
using System.Collections.Generic;
using System.IO;
using System.Threading;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Markup;
using System.Windows.Media;
using System.Windows.Threading;
using System.Xml;

namespace Nilam
{
    /// <summary>
    /// Alt+Space opens a search box over everything; typing finds apps from
    /// the Start menu, Enter starts the highlighted one. The index is read in
    /// the background, and the window is made on first use and kept hidden
    /// between uses so it opens instantly.
    /// </summary>
    internal class Launcher : IDisposable
    {
        internal const int MaxResults = 8;
        internal const double Width = 640;

        private const int HotkeyId = 0x4E4C;              // "NL"
        private const int WM_HOTKEY = 0x0312;
        private const uint MOD_ALT = 0x0001;
        private const uint MOD_NOREPEAT = 0x4000;
        private const uint VK_SPACE = 0x20;

        /// <summary>A newer index is read in the background when the box opens after this long.</summary>
        private static readonly TimeSpan IndexAge = TimeSpan.FromMinutes(2);

        private readonly Store store;
        private readonly Dispatcher dispatcher;
        private readonly DispatcherTimer retry;
        private readonly DispatcherTimer firstScan;
        private readonly Dictionary<string, ImageSource> icons = new Dictionary<string, ImageSource>(StringComparer.OrdinalIgnoreCase);

        private HwndSource source;
        private bool registered;
        private bool warned;

        private List<AppEntry> apps = new List<AppEntry>();
        private DateTime scannedAt = DateTime.MinValue;
        private bool scanning;

        private Window window;
        private TextBox query;
        private TextBlock hint;
        private ListBox results;
        private Border divider;
        private readonly List<Action> rowActions = new List<Action>();
        private readonly List<Action> rowAdminActions = new List<Action>();

        internal Launcher(Store store, Dispatcher dispatcher)
        {
            this.store = store;
            this.dispatcher = dispatcher;

            HwndSourceParameters p = new HwndSourceParameters(AppInfo.Name + "Launcher");
            p.Width = 0;
            p.Height = 0;
            p.WindowStyle = unchecked((int)0x80000000);     // WS_POPUP, never shown
            p.ExtendedWindowStyle = 0x00000080;             // WS_EX_TOOLWINDOW
            source = new HwndSource(p);
            source.AddHook(WndProc);

            // Another app may hold Alt+Space (Flow Launcher, PowerToys Run).
            // Keep asking, so the key starts working here once it lets go.
            retry = new DispatcherTimer();
            retry.Interval = TimeSpan.FromSeconds(15);
            retry.Tick += delegate { Register(); };
            Register();

            // Not at once: the cards are being built and shown at start-up.
            firstScan = new DispatcherTimer();
            firstScan.Interval = TimeSpan.FromSeconds(8);
            firstScan.Tick += delegate
            {
                firstScan.Stop();
                Rescan();
            };
            firstScan.Start();
        }

        private void Register()
        {
            if (registered || source == null) return;
            registered = Native.RegisterHotKey(source.Handle, HotkeyId, MOD_ALT | MOD_NOREPEAT, VK_SPACE);
            if (registered)
            {
                retry.Stop();
                Log.Info("launcher", "Alt+Space registered");
                return;
            }
            if (!warned)
            {
                warned = true;
                Log.Warn("launcher", "Alt+Space is held by another app; trying again every 15 seconds");
            }
            retry.Start();
        }

        private IntPtr WndProc(IntPtr hwnd, int msg, IntPtr wParam, IntPtr lParam, ref bool handled)
        {
            if (msg == WM_HOTKEY && wParam.ToInt32() == HotkeyId)
            {
                handled = true;
                Toggle();
            }
            return IntPtr.Zero;
        }

        // ---------------------------------------------------------------- index
        private void Rescan()
        {
            if (scanning) return;
            scanning = true;
            Thread t = new Thread(delegate()
            {
                List<AppEntry> found = null;
                try
                {
                    found = AppScanner.Scan();
                }
                catch (Exception ex)
                {
                    Log.Error("launcher", ex);
                }
                dispatcher.BeginInvoke(new Action(delegate
                {
                    scanning = false;
                    if (found == null) return;
                    apps = found;
                    scannedAt = DateTime.UtcNow;
                    if (window != null && window.IsVisible) Refresh();
                }));
            });
            t.SetApartmentState(ApartmentState.STA);    // Shell.Application needs one
            t.IsBackground = true;
            t.Name = "launcher index";
            t.Start();
        }

        // ---------------------------------------------------------------- window
        private void Toggle()
        {
            if (window != null && window.IsVisible)
            {
                Hide();
                return;
            }
            Show();
        }

        private void Show()
        {
            if (window == null) Build();
            if (DateTime.UtcNow - scannedAt > IndexAge) Rescan();

            Rect area = AreaUnderCursor();
            window.Left = area.Left + Math.Max(0, (area.Width - Width) / 2);
            window.Top = area.Top + area.Height * 0.22;

            query.Text = "";
            Refresh();
            window.Show();
            // The hotkey message is what lets this process take the
            // foreground; without it Windows would only flash the taskbar.
            window.Activate();
            Native.SetForegroundWindow(new WindowInteropHelper(window).Handle);
            query.Focus();
            Keyboard.Focus(query);
        }

        private void Hide()
        {
            if (window != null && window.IsVisible) window.Hide();
        }

        private static Rect AreaUnderCursor()
        {
            List<Rect> areas = Native.WorkAreas();
            if (areas.Count == 0) return SystemParameters.WorkArea;
            Native.POINT p;
            if (Native.GetCursorPos(out p))
            {
                double scale = Native.SystemScale();
                Point at = new Point(p.X / scale, p.Y / scale);
                foreach (Rect a in areas)
                {
                    if (a.Contains(at)) return a;
                }
            }
            return areas[0];
        }

        private void Build()
        {
            using (StringReader sr = new StringReader(Markup(SystemParameters.HighContrast)))
            using (XmlReader xr = XmlReader.Create(sr))
            {
                window = (Window)XamlReader.Load(xr);
            }
            query = (TextBox)window.FindName("Query");
            hint = (TextBlock)window.FindName("Hint");
            results = (ListBox)window.FindName("Results");
            divider = (Border)window.FindName("Divider");

            window.SourceInitialized += delegate
            {
                // Out of Alt+Tab, like the cards.
                Native.MakeToolWindowOnly(new WindowInteropHelper(window).Handle);
            };
            window.Deactivated += delegate { Hide(); };
            query.TextChanged += delegate { Refresh(); };
            query.PreviewKeyDown += OnKey;
        }

        private void OnKey(object sender, KeyEventArgs e)
        {
            int count = results.Items.Count;
            switch (e.Key)
            {
                case Key.Escape:
                    e.Handled = true;
                    Hide();
                    break;
                case Key.Down:
                case Key.Up:
                    e.Handled = true;
                    if (count == 0) break;
                    int step = e.Key == Key.Down ? 1 : -1;
                    results.SelectedIndex = ((results.SelectedIndex < 0 ? 0 : results.SelectedIndex + step) + count) % count;
                    results.ScrollIntoView(results.SelectedItem);
                    break;
                case Key.Enter:
                    e.Handled = true;
                    bool admin = (Keyboard.Modifiers & (ModifierKeys.Control | ModifierKeys.Shift)) ==
                                 (ModifierKeys.Control | ModifierKeys.Shift);
                    Run(results.SelectedIndex < 0 ? 0 : results.SelectedIndex, admin);
                    break;
            }
        }

        private void Run(int index, bool admin)
        {
            if (index < 0 || index >= rowActions.Count) return;
            // Started while this window still has the foreground, so the app
            // it starts may take it over; hidden straight after.
            (admin ? rowAdminActions[index] : rowActions[index])();
            Hide();
        }

        // ---------------------------------------------------------------- results
        private void Refresh()
        {
            string text = query.Text;
            hint.Visibility = text.Length == 0 ? Visibility.Visible : Visibility.Collapsed;

            results.Items.Clear();
            rowActions.Clear();
            rowAdminActions.Clear();

            string q = AppMatcher.Normalise(text);
            if (q.Length > 0)
            {
                foreach (AppEntry app in AppMatcher.Rank(apps, q, store.Launches, MaxResults))
                {
                    AppEntry chosen = app;
                    AddRow(app.Name, KindLabel(app), IconFor(app), null,
                           delegate { Start(chosen, false); }, delegate { Start(chosen, true); });
                }
                string term = text.Trim();
                string url = "https://www.google.com/search?q=" + Uri.EscapeDataString(term);
                Action web = delegate { ShellLaunch.Open(url, "", "", false); };
                AddRow("Search the web for \u201C" + term + "\u201D", "Google", null, "\uE774", web, web);
            }

            bool any = results.Items.Count > 0;
            results.Visibility = any ? Visibility.Visible : Visibility.Collapsed;
            divider.Visibility = results.Visibility;
            if (any) results.SelectedIndex = 0;
        }

        private static string KindLabel(AppEntry app)
        {
            switch (app.Kind)
            {
                case AppKind.Packaged: return "App";
                case AppKind.Program: return "Program";
                default:
                    return app.Target.EndsWith(".url", StringComparison.OrdinalIgnoreCase) ? "Link" : "App";
            }
        }

        private void Start(AppEntry app, bool admin)
        {
            if (!ShellLaunch.Launch(app, admin)) return;
            store.CountLaunch(app.Key);
        }

        private ImageSource IconFor(AppEntry app)
        {
            ImageSource icon;
            if (icons.TryGetValue(app.Key, out icon)) return icon;
            icon = ShellLaunch.Icon(app);
            icons[app.Key] = icon;              // a miss is remembered too
            return icon;
        }

        private void AddRow(string title, string kind, ImageSource icon, string glyph, Action run, Action runAdmin)
        {
            DockPanel row = new DockPanel();

            FrameworkElement picture;
            if (icon != null)
            {
                Image img = new Image();
                img.Source = icon;
                RenderOptions.SetBitmapScalingMode(img, BitmapScalingMode.HighQuality);
                picture = img;
            }
            else
            {
                TextBlock g = new TextBlock();
                g.Text = glyph ?? "\uE71D";
                g.FontFamily = new FontFamily("Segoe Fluent Icons, Segoe MDL2 Assets");
                g.FontSize = 20;
                g.TextAlignment = TextAlignment.Center;
                g.VerticalAlignment = VerticalAlignment.Center;
                g.Foreground = (Brush)window.Resources["Text2"];
                picture = g;
            }
            picture.Width = 28;
            picture.Height = 28;
            picture.Margin = new Thickness(0, 0, 14, 0);
            picture.VerticalAlignment = VerticalAlignment.Center;
            DockPanel.SetDock(picture, Dock.Left);
            row.Children.Add(picture);

            TextBlock label = new TextBlock();
            label.Text = kind;
            label.FontSize = 12;
            label.Foreground = (Brush)window.Resources["Text3"];
            label.VerticalAlignment = VerticalAlignment.Center;
            label.Margin = new Thickness(12, 0, 0, 0);
            DockPanel.SetDock(label, Dock.Right);
            row.Children.Add(label);

            TextBlock name = new TextBlock();
            name.Text = title;
            name.FontSize = 15;
            name.Foreground = (Brush)window.Resources["Text"];
            name.TextTrimming = TextTrimming.CharacterEllipsis;
            name.VerticalAlignment = VerticalAlignment.Center;
            row.Children.Add(name);

            ListBoxItem item = new ListBoxItem();
            item.Content = row;
            item.Focusable = false;
            System.Windows.Automation.AutomationProperties.SetName(item, title);
            int index = results.Items.Count;
            item.MouseLeftButtonUp += delegate { Run(index, false); };
            results.Items.Add(item);
            rowActions.Add(run);
            rowAdminActions.Add(runAdmin);
        }

        public void Dispose()
        {
            retry.Stop();
            firstScan.Stop();
            if (source != null)
            {
                if (registered) Native.UnregisterHotKey(source.Handle, HotkeyId);
                registered = false;
                source.RemoveHook(WndProc);
                source.Dispose();
                source = null;
            }
            if (window != null)
            {
                window.Close();
                window = null;
            }
        }

        // ---------------------------------------------------------------- markup
        /// <summary>The window, with its colours filled in. Dark like the cards, or the contrast theme's.</summary>
        internal static string Markup(bool highContrast)
        {
            string xaml = Xaml.Replace("__WIDTH__", Width.ToString(System.Globalization.CultureInfo.InvariantCulture));
            if (highContrast)
            {
                return xaml.Replace("__BG__", "#FF000000").Replace("__BORDER__", "#FFFFFFFF")
                           .Replace("__TEXT__", "#FFFFFFFF").Replace("__TEXT2__", "#FFFFFFFF").Replace("__TEXT3__", "#FFFFFFFF")
                           .Replace("__HOVER__", "#FF1A1A1A").Replace("__SELECTED__", "#FF3A3A3A")
                           .Replace("__SELSTROKE__", "#FFFFFFFF");
            }
            return xaml.Replace("__BG__", "#FC161619").Replace("__BORDER__", "#2AFFFFFF")
                       .Replace("__TEXT__", "#FFFFFFFF").Replace("__TEXT2__", "#B3FFFFFF").Replace("__TEXT3__", "#73FFFFFF")
                       .Replace("__HOVER__", "#12FFFFFF").Replace("__SELECTED__", "#24FFFFFF")
                       .Replace("__SELSTROKE__", "#00FFFFFF");
        }

        private const string Xaml =
@"<Window xmlns=""http://schemas.microsoft.com/winfx/2006/xaml/presentation""
        xmlns:x=""http://schemas.microsoft.com/winfx/2006/xaml""
        Title=""Nilam search""
        WindowStyle=""None"" AllowsTransparency=""True"" Background=""Transparent""
        ShowInTaskbar=""False"" ResizeMode=""NoResize"" Topmost=""True""
        Width=""__WIDTH__"" SizeToContent=""Height"" ShowActivated=""True""
        FontFamily=""Segoe UI"" UseLayoutRounding=""True"" SnapsToDevicePixels=""True""
        TextOptions.TextFormattingMode=""Display"">
  <Window.Resources>
    <SolidColorBrush x:Key=""Text"" Color=""__TEXT__""/>
    <SolidColorBrush x:Key=""Text2"" Color=""__TEXT2__""/>
    <SolidColorBrush x:Key=""Text3"" Color=""__TEXT3__""/>
    <Style TargetType=""ListBoxItem"">
      <Setter Property=""FocusVisualStyle"" Value=""{x:Null}""/>
      <Setter Property=""Template"">
        <Setter.Value>
          <ControlTemplate TargetType=""ListBoxItem"">
            <Border x:Name=""Bd"" CornerRadius=""10"" Background=""Transparent"" BorderBrush=""Transparent""
                    BorderThickness=""1"" Padding=""12,9,14,9"" Margin=""0,1,0,1"">
              <ContentPresenter/>
            </Border>
            <ControlTemplate.Triggers>
              <Trigger Property=""IsMouseOver"" Value=""True"">
                <Setter TargetName=""Bd"" Property=""Background"" Value=""__HOVER__""/>
              </Trigger>
              <Trigger Property=""IsSelected"" Value=""True"">
                <Setter TargetName=""Bd"" Property=""Background"" Value=""__SELECTED__""/>
                <Setter TargetName=""Bd"" Property=""BorderBrush"" Value=""__SELSTROKE__""/>
              </Trigger>
            </ControlTemplate.Triggers>
          </ControlTemplate>
        </Setter.Value>
      </Setter>
    </Style>
  </Window.Resources>
  <Border CornerRadius=""16"" Background=""__BG__"" BorderBrush=""__BORDER__"" BorderThickness=""1"" Padding=""8"">
    <StackPanel>
      <DockPanel Margin=""14,10,14,10"">
        <TextBlock DockPanel.Dock=""Left"" Text=""&#xE721;"" FontFamily=""Segoe Fluent Icons, Segoe MDL2 Assets""
                   FontSize=""18"" Foreground=""__TEXT2__"" VerticalAlignment=""Center"" Margin=""0,1,14,0""/>
        <Grid>
          <TextBlock x:Name=""Hint"" Text=""Search apps"" FontSize=""20"" Foreground=""__TEXT3__""
                     VerticalAlignment=""Center"" Margin=""3,0,0,0"" IsHitTestVisible=""False""/>
          <TextBox x:Name=""Query"" FontSize=""20"" Foreground=""__TEXT__"" CaretBrush=""__TEXT__""
                   Background=""Transparent"" BorderThickness=""0"" VerticalContentAlignment=""Center""
                   SelectionBrush=""#FF4CC2FF"" AutomationProperties.Name=""Search apps""/>
        </Grid>
      </DockPanel>
      <Border x:Name=""Divider"" Height=""1"" Background=""__BORDER__"" Margin=""6,0,6,6"" Visibility=""Collapsed""/>
      <ListBox x:Name=""Results"" Background=""Transparent"" BorderThickness=""0"" Focusable=""False""
               Visibility=""Collapsed"" Padding=""0""
               ScrollViewer.HorizontalScrollBarVisibility=""Disabled""
               ScrollViewer.VerticalScrollBarVisibility=""Disabled""
               AutomationProperties.Name=""Results""/>
    </StackPanel>
  </Border>
</Window>";
    }
}
