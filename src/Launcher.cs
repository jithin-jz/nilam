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
        /// <summary>A scan has finished, found or not; until then the results say so.</summary>
        private bool loaded;
        /// <summary>Enter pressed before the first scan finished: 1 to open the best match then, 2 as administrator.</summary>
        private int pendingRun;

        // Icons are read on a background thread: the first one can take over
        // a second while the shell's image list starts, and a keystroke must
        // never wait for that.
        private readonly Queue<AppEntry> iconQueue = new Queue<AppEntry>();
        private readonly HashSet<string> iconPending = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        private bool iconWorker;

        private Window window;
        private TextBox query;
        private TextBlock hint;
        private ListBox results;
        private Border divider;
        private Rect area;
        private double preferredTop;
        /// <summary>A null action marks the "Finding apps" row.</summary>
        private readonly List<Action> rowActions = new List<Action>();
        private readonly List<Action> rowAdminActions = new List<Action>();
        private readonly List<KeyValuePair<string, Image>> rowIcons = new List<KeyValuePair<string, Image>>();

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
                // Opening the box before now has read the index already.
                if (scannedAt == DateTime.MinValue) Rescan();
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
                    loaded = true;
                    if (found != null)
                    {
                        apps = found;
                        scannedAt = DateTime.UtcNow;
                    }
                    int pending = pendingRun;
                    pendingRun = 0;
                    if (window == null || !window.IsVisible) return;
                    Refresh(true);
                    // Enter was pressed while the index was being read. With
                    // no index at all, the only row left is the web search,
                    // and the name of an app is not sent to Google unasked.
                    if (pending != 0 && apps.Count > 0) Run(0, pending == 2);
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

            area = AreaUnderCursor();
            preferredTop = area.Top + area.Height * 0.22;
            window.Left = area.Left + Math.Max(0, (area.Width - Width) / 2);
            window.Top = preferredTop;

            query.Text = "";
            Refresh(false);
            Fit();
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
            pendingRun = 0;
            if (window != null && window.IsVisible) window.Hide();
        }

        /// <summary>
        /// Moves the box up as far as it must to keep nine rows on a short
        /// screen, where 22% down plus the list would run off the bottom.
        /// </summary>
        private void Fit()
        {
            if (window == null || area.IsEmpty) return;
            double lowest = area.Bottom - window.ActualHeight - 12;
            window.Top = Math.Max(area.Top, Math.Min(preferredTop, lowest));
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
            window.SizeChanged += delegate { Fit(); };
            query.TextChanged += delegate
            {
                // An Enter waiting for the index was for the earlier text.
                pendingRun = 0;
                Refresh(false);
            };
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
            Action action = admin ? rowAdminActions[index] : rowActions[index];
            if (action == null)
            {
                // "Finding apps": open the best match as soon as there is one.
                pendingRun = admin ? 2 : 1;
                return;
            }
            // Started while this window still has the foreground, so the app
            // it starts may take it over; hidden straight after.
            try
            {
                action();
            }
            finally
            {
                Hide();
            }
        }

        // ---------------------------------------------------------------- results
        /// <param name="keepSelection">
        /// True when a new index arrives under an open box: the row the person
        /// has moved to stays chosen if it is still there.
        /// </param>
        private void Refresh(bool keepSelection)
        {
            string text = query.Text;
            hint.Visibility = text.Length == 0 ? Visibility.Visible : Visibility.Collapsed;

            string kept = null;
            ListBoxItem selected = results.SelectedItem as ListBoxItem;
            if (keepSelection && selected != null) kept = System.Windows.Automation.AutomationProperties.GetName(selected);

            results.Items.Clear();
            rowActions.Clear();
            rowAdminActions.Clear();
            rowIcons.Clear();

            string q = AppMatcher.Normalise(text);
            if (q.Length > 0)
            {
                if (!loaded)
                {
                    AddRow("Finding apps\u2026", "", null, "\uE895", null, null);
                }
                foreach (AppEntry app in AppMatcher.Rank(apps, q, store.Launches, MaxResults))
                {
                    AppEntry chosen = app;
                    AddRow(app.Name, KindLabel(app), app, null,
                           delegate { Start(chosen, false); }, delegate { Start(chosen, true); });
                }
                string term = AppMatcher.Collapse(text);
                string url = "https://www.google.com/search?q=" + Uri.EscapeDataString(term);
                Action web = delegate { OpenWeb(url); };
                AddRow("Search the web for \u201C" + term + "\u201D", "Google", null, "\uE774", web, web);
            }

            bool any = results.Items.Count > 0;
            results.Visibility = any ? Visibility.Visible : Visibility.Collapsed;
            divider.Visibility = results.Visibility;
            if (!any) return;
            int index = 0;
            if (kept != null)
            {
                for (int i = 0; i < results.Items.Count; i++)
                {
                    if (System.Windows.Automation.AutomationProperties.GetName((ListBoxItem)results.Items[i]) == kept)
                    {
                        index = i;
                        break;
                    }
                }
            }
            results.SelectedIndex = index;
        }

        private static void OpenWeb(string url)
        {
            try
            {
                ShellLaunch.Open(url, "", "", false);
            }
            catch (Exception ex)
            {
                // No browser, or none that would take it: logged, and the box closes.
                Log.Error("launcher", ex);
            }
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

        // ---------------------------------------------------------------- icons
        /// <summary>Reads the app's icon on the icon thread, unless it is cached or already on its way.</summary>
        private void RequestIcon(AppEntry app)
        {
            lock (iconQueue)
            {
                if (!iconPending.Add(app.Key)) return;
                iconQueue.Enqueue(app);
                if (iconWorker) return;
                iconWorker = true;
            }
            Thread t = new Thread(IconLoop);
            t.SetApartmentState(ApartmentState.STA);    // IShellLink and the image list need one
            t.IsBackground = true;
            t.Name = "launcher icons";
            t.Start();
        }

        /// <summary>Runs until the queue is empty. Every image it makes is frozen, so any thread may draw it.</summary>
        private void IconLoop()
        {
            while (true)
            {
                AppEntry app;
                lock (iconQueue)
                {
                    if (iconQueue.Count == 0)
                    {
                        iconWorker = false;
                        return;
                    }
                    app = iconQueue.Dequeue();
                }
                ImageSource icon = null;
                try
                {
                    icon = ShellLaunch.Icon(app);
                }
                catch (Exception ex)
                {
                    Log.Error("launcher", ex);
                }
                string key = app.Key;
                dispatcher.BeginInvoke(new Action(delegate
                {
                    icons[key] = icon;              // a miss is remembered too
                    lock (iconQueue) iconPending.Remove(key);
                    foreach (KeyValuePair<string, Image> row in rowIcons)
                    {
                        if (string.Equals(row.Key, key, StringComparison.OrdinalIgnoreCase)) ShowIcon(row.Value, icon);
                    }
                }));
            }
        }

        /// <summary>The icon in place, or the generic app glyph beside it when there is none.</summary>
        private static void ShowIcon(Image image, ImageSource icon)
        {
            image.Source = icon;
            image.Visibility = icon != null ? Visibility.Visible : Visibility.Collapsed;
            Grid holder = image.Parent as Grid;
            if (holder != null && holder.Children.Count > 1)
            {
                holder.Children[1].Visibility = icon != null ? Visibility.Collapsed : Visibility.Visible;
            }
        }

        /// <param name="app">The app whose icon the row shows; null for a row with only a glyph.</param>
        private void AddRow(string title, string kind, AppEntry app, string glyph, Action run, Action runAdmin)
        {
            DockPanel row = new DockPanel();

            Grid picture = new Grid();
            Image img = new Image();
            RenderOptions.SetBitmapScalingMode(img, BitmapScalingMode.HighQuality);
            TextBlock g = new TextBlock();
            g.Text = glyph ?? "\uE71D";
            g.FontFamily = new FontFamily("Segoe Fluent Icons, Segoe MDL2 Assets");
            g.FontSize = 20;
            g.TextAlignment = TextAlignment.Center;
            g.VerticalAlignment = VerticalAlignment.Center;
            g.Foreground = (Brush)window.Resources["Text2"];
            picture.Children.Add(img);
            picture.Children.Add(g);
            if (app == null)
            {
                img.Visibility = Visibility.Collapsed;
            }
            else
            {
                ImageSource icon;
                if (icons.TryGetValue(app.Key, out icon))
                {
                    ShowIcon(img, icon);
                }
                else
                {
                    // Blank until it arrives, which is usually before the
                    // next frame; the glyph would only flash.
                    g.Visibility = Visibility.Collapsed;
                    RequestIcon(app);
                }
                rowIcons.Add(new KeyValuePair<string, Image>(app.Key, img));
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
                   Background=""Transparent"" BorderThickness=""0"" VerticalContentAlignment=""Center"" MaxLength=""200""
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
