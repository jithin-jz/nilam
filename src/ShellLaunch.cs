using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Reflection;
using System.Text;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Xml;

namespace Nilam
{
    /// <summary>
    /// Starts what the launcher found, and draws its icon.
    ///
    /// Nilam is a 32-bit process (see build.cmd), and a 32-bit process that
    /// opens a shortcut to C:\Windows\System32\cmd.exe gets the 32-bit cmd from
    /// SysWOW64: file-system redirection applies to everything it starts. So
    /// files are not opened here but handed to Explorer, through the desktop's
    /// own folder view - the way the Start menu and taskbar start them. The app
    /// then runs as Explorer's child, 64-bit, with the shortcut's arguments,
    /// working folder and taskbar identity intact.
    ///
    /// Explorer is never started with a command line for this. Running
    /// "explorer.exe shell:AppsFolder\..." spawns a helper Explorer that hands
    /// the work back through COM, and that path has been seen to loop. Store
    /// apps go through IApplicationActivationManager instead, which is the API
    /// meant for exactly this.
    /// </summary>
    internal static class ShellLaunch
    {
        internal static bool Launch(AppEntry app, bool asAdmin)
        {
            try
            {
                if (app.Kind == AppKind.Packaged)
                {
                    ActivatePackaged(app.Target);
                    return true;
                }
                // The scan already turns these into the app they open; this is
                // the last line of defence against opening one as it is.
                string target, arguments;
                if (app.Kind == AppKind.Shortcut && ReadShortcut(app.Target, out target, out arguments))
                {
                    string id = AppMatcher.AppsFolderId(target, arguments);
                    if (id != null)
                    {
                        if (!AppMatcher.IsPackagedId(id))
                        {
                            Log.Warn("launcher", "not opening " + app.Target + ": it goes through explorer.exe shell:AppsFolder");
                            return false;
                        }
                        ActivatePackaged(id);
                        return true;
                    }
                }
                string dir = app.Kind == AppKind.Program ? Path.GetDirectoryName(app.Target) : "";
                return Open(app.Target, "", dir, asAdmin);
            }
            catch (Exception ex)
            {
                Log.Error("launcher", ex);
                return false;
            }
        }

        /// <summary>Opens a file or address through Explorer, or here if Explorer cannot take it.</summary>
        internal static bool Open(string file, string args, string dir, bool asAdmin)
        {
            try
            {
                if (OpenThroughExplorer(file, args, dir, asAdmin ? "runas" : "")) return true;
            }
            catch (Exception ex)
            {
                // Explorer restarting, or not the shell at all. Fall through.
                Log.Warn("launcher", "Explorer could not open it: " + ex.Message);
            }
            ProcessStartInfo psi = new ProcessStartInfo(file);
            psi.UseShellExecute = true;
            if (!string.IsNullOrEmpty(args)) psi.Arguments = args;
            if (!string.IsNullOrEmpty(dir)) psi.WorkingDirectory = dir;
            if (asAdmin) psi.Verb = "runas";
            Process.Start(psi);
            return true;
        }

        // ---- Explorer's ShellExecute ----------------------------------------
        private const int CSIDL_DESKTOP = 0;
        private const int SWC_DESKTOP = 8;
        private const int SWFO_NEEDDISPATCH = 1;
        private const uint SVGIO_BACKGROUND = 0;
        private const int SW_SHOWNORMAL = 1;

        private static readonly Guid SID_STopLevelBrowser = new Guid("4C96BE40-915C-11CF-99D3-00AA004AE837");
        private static readonly Guid IID_IShellBrowser = new Guid("000214E2-0000-0000-C000-000000000046");
        private static readonly Guid IID_IDispatch = new Guid("00020400-0000-0000-C000-000000000046");

        private static bool OpenThroughExplorer(string file, string args, string dir, string verb)
        {
            object windows = null, desktop = null, browserObj = null, view = null, folderView = null, shellApp = null;
            try
            {
                Type t = Type.GetTypeFromCLSID(new Guid("9BA05972-F6A8-11CF-A442-00A0C90A8F39"));
                windows = Activator.CreateInstance(t);
                object loc = CSIDL_DESKTOP;
                object root = null;
                int hwnd;
                desktop = ((IShellWindows)windows).FindWindowSW(ref loc, ref root, SWC_DESKTOP, out hwnd, SWFO_NEEDDISPATCH);
                if (desktop == null) return false;

                Guid sid = SID_STopLevelBrowser, iid = IID_IShellBrowser;
                browserObj = ((IServiceProvider)desktop).QueryService(ref sid, ref iid);
                view = ((IShellBrowser)browserObj).QueryActiveShellView();
                Guid disp = IID_IDispatch;
                folderView = ((IShellView)view).GetItemObject(SVGIO_BACKGROUND, ref disp);
                shellApp = folderView.GetType().InvokeMember("Application", BindingFlags.GetProperty, null, folderView, null);

                // The launcher is the foreground window right now; this lets
                // Explorer hand that on to the app it starts, so the app opens
                // in front instead of flashing on the taskbar.
                uint explorerPid;
                Native.GetWindowThreadProcessId(new IntPtr(hwnd), out explorerPid);
                if (explorerPid != 0) Native.AllowSetForegroundWindow((int)explorerPid);

                shellApp.GetType().InvokeMember("ShellExecute", BindingFlags.InvokeMethod, null, shellApp,
                    new object[] { file, args ?? "", dir ?? "", verb ?? "", SW_SHOWNORMAL });
                return true;
            }
            finally
            {
                Release(shellApp);
                Release(folderView);
                Release(view);
                Release(browserObj);
                Release(desktop);
                Release(windows);
            }
        }

        private static void Release(object com)
        {
            if (com != null && Marshal.IsComObject(com)) Marshal.ReleaseComObject(com);
        }

        [ComImport, Guid("85CB6900-4D95-11CF-960C-0080C7F4EE85"), InterfaceType(ComInterfaceType.InterfaceIsDual)]
        private interface IShellWindows
        {
            // Unused slots, declared only so FindWindowSW lands in the right place.
            void _Count();
            void _Item();
            void _NewEnum();
            void _Register();
            void _RegisterPending();
            void _Revoke();
            void _OnNavigate();
            void _OnActivated();
            [return: MarshalAs(UnmanagedType.IDispatch)]
            object FindWindowSW([In] ref object pvarLoc, [In] ref object pvarLocRoot, int swClass, out int pHwnd, int swfwOptions);
        }

        [ComImport, Guid("6D5140C1-7436-11CE-8034-00AA006009FA"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        private interface IServiceProvider
        {
            [return: MarshalAs(UnmanagedType.IUnknown)]
            object QueryService(ref Guid guidService, ref Guid riid);
        }

        [ComImport, Guid("000214E2-0000-0000-C000-000000000046"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        private interface IShellBrowser
        {
            void _GetWindow();
            void _ContextSensitiveHelp();
            void _InsertMenusSB();
            void _SetMenuSB();
            void _RemoveMenusSB();
            void _SetStatusTextSB();
            void _EnableModelessSB();
            void _TranslateAcceleratorSB();
            void _BrowseObject();
            void _GetViewStateStream();
            void _GetControlWindow();
            void _SendControlMsg();
            [return: MarshalAs(UnmanagedType.IUnknown)]
            object QueryActiveShellView();
        }

        [ComImport, Guid("000214E3-0000-0000-C000-000000000046"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        private interface IShellView
        {
            void _GetWindow();
            void _ContextSensitiveHelp();
            void _TranslateAccelerator();
            void _EnableModeless();
            void _UIActivate();
            void _Refresh();
            void _CreateViewWindow();
            void _DestroyViewWindow();
            void _GetCurrentInfo();
            void _AddPropertySheetPages();
            void _SaveViewState();
            void _SelectItem();
            [return: MarshalAs(UnmanagedType.IUnknown)]
            object GetItemObject(uint uItem, ref Guid riid);
        }

        // ---- Store apps -----------------------------------------------------
        [ComImport, Guid("2E941141-7F97-4756-BA1D-9DECDE894A3D"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        private interface IApplicationActivationManager
        {
            void ActivateApplication([MarshalAs(UnmanagedType.LPWStr)] string appUserModelId,
                                     [MarshalAs(UnmanagedType.LPWStr)] string arguments, int options, out uint processId);
        }

        [ComImport, Guid("45BA127D-10A8-46EA-8AB7-56EA9078943C")]
        private class ApplicationActivationManager
        {
        }

        private static void ActivatePackaged(string aumid)
        {
            object manager = new ApplicationActivationManager();
            try
            {
                uint pid;
                ((IApplicationActivationManager)manager).ActivateApplication(aumid, null, 0, out pid);
            }
            finally
            {
                Release(manager);
            }
        }

        // ---- icons ----------------------------------------------------------
        [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
        private struct SHFILEINFO
        {
            internal IntPtr hIcon;
            internal int iIcon;
            internal uint dwAttributes;
            [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 260)]
            internal string szDisplayName;
            [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 80)]
            internal string szTypeName;
        }

        private const uint SHGFI_SYSICONINDEX = 0x4000;
        private const uint SHGFI_LARGEICON = 0x0;
        private const uint ILD_TRANSPARENT = 0x1;
        private const uint SLGP_RAWPATH = 0x4;

        [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
        private static extern IntPtr SHGetFileInfo(string path, uint attributes, ref SHFILEINFO info, uint size, uint flags);

        [DllImport("comctl32.dll")]
        private static extern IntPtr ImageList_GetIcon(IntPtr imageList, int index, uint flags);

        [ComImport, Guid("000214F9-0000-0000-C000-000000000046"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        private interface IShellLinkW
        {
            void GetPath([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder file, int size, IntPtr findData, uint flags);
            void _GetIDList();
            void _SetIDList();
            void _GetDescription();
            void _SetDescription();
            void _GetWorkingDirectory();
            void _SetWorkingDirectory();
            void GetArguments([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder arguments, int size);
            void _SetArguments();
            void _GetHotkey();
            void _SetHotkey();
            void _GetShowCmd();
            void _SetShowCmd();
            void GetIconLocation([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder path, int size, out int index);
        }

        [ComImport, Guid("00021401-0000-0000-C000-000000000046")]
        private class ShellLink
        {
        }

        /// <summary>
        /// The app's icon at the system's large size, or null. Taken from the
        /// system image list rather than with SHGFI_ICON, which would add the
        /// shortcut arrow to every shortcut.
        /// </summary>
        internal static ImageSource Icon(AppEntry app)
        {
            if (app.IconShortcut != null)
            {
                ImageSource own = ShortcutImage(app.IconShortcut);
                if (own != null) return own;
            }
            if (app.Kind == AppKind.Packaged) return PackageLogo(app.Target);
            IntPtr icon = IntPtr.Zero;
            try
            {
                if (app.Kind == AppKind.Program)
                {
                    icon = FileIcon(NativePath(app.Target));
                }
                else
                {
                    if (app.Target.EndsWith(".lnk", StringComparison.OrdinalIgnoreCase)) icon = ShortcutIcon(app.Target);
                    if (icon == IntPtr.Zero) icon = FileIcon(app.Target);
                }
                if (icon == IntPtr.Zero) return null;
                BitmapSource image = Imaging.CreateBitmapSourceFromHIcon(icon, Int32Rect.Empty,
                                                                         BitmapSizeOptions.FromEmptyOptions());
                image.Freeze();
                return image;
            }
            catch (Exception ex)
            {
                Log.Warn("launcher", "no icon for " + app.Name + ": " + ex.Message);
                return null;
            }
            finally
            {
                if (icon != IntPtr.Zero) Native.DestroyIcon(icon);
            }
        }

        private static ImageSource ShortcutImage(string lnk)
        {
            IntPtr icon = IntPtr.Zero;
            try
            {
                icon = ShortcutIcon(lnk);
                if (icon == IntPtr.Zero) return null;
                BitmapSource image = Imaging.CreateBitmapSourceFromHIcon(icon, Int32Rect.Empty,
                                                                         BitmapSizeOptions.FromEmptyOptions());
                image.Freeze();
                return image;
            }
            catch (Exception ex)
            {
                Log.Warn("launcher", "no icon for " + lnk + ": " + ex.Message);
                return null;
            }
            finally
            {
                if (icon != IntPtr.Zero) Native.DestroyIcon(icon);
            }
        }

        /// <summary>
        /// What a .lnk points at and with which arguments, as stored, without
        /// opening it. False when it cannot be read.
        /// </summary>
        internal static bool ReadShortcut(string lnk, out string target, out string arguments)
        {
            target = null;
            arguments = null;
            object link = null;
            try
            {
                link = new ShellLink();
                ((System.Runtime.InteropServices.ComTypes.IPersistFile)link).Load(lnk, 0);
                IShellLinkW shellLink = (IShellLinkW)link;
                StringBuilder path = new StringBuilder(1024);
                shellLink.GetPath(path, path.Capacity, IntPtr.Zero, SLGP_RAWPATH);
                StringBuilder args = new StringBuilder(4096);
                shellLink.GetArguments(args, args.Capacity);
                target = path.ToString();
                arguments = args.ToString();
                return true;
            }
            catch (Exception)
            {
                return false;
            }
            finally
            {
                if (link != null) Release(link);
            }
        }

        private static IntPtr FileIcon(string path)
        {
            SHFILEINFO info = new SHFILEINFO();
            IntPtr list = SHGetFileInfo(path, 0, ref info, (uint)Marshal.SizeOf(typeof(SHFILEINFO)),
                                        SHGFI_SYSICONINDEX | SHGFI_LARGEICON);
            return list == IntPtr.Zero ? IntPtr.Zero : ImageList_GetIcon(list, info.iIcon, ILD_TRANSPARENT);
        }

        /// <summary>
        /// A Store app's logo is an image in its package, not an icon
        /// resource, and in a 32-bit process the shell has only a blank page
        /// for it. So the package's manifest is read here for the logo it
        /// names, and the file variant drawn for the taskbar is loaded.
        /// </summary>
        private static ImageSource PackageLogo(string aumid)
        {
            try
            {
                int bang = aumid.IndexOf('!');
                if (bang <= 0) return null;
                string appId = aumid.Substring(bang + 1);
                int pixels = (int)Math.Round(32 * Native.SystemScale());
                string file = null;
                // A family holds the app's own package and, often, resource
                // packages beside it; only the first has the app in its manifest.
                foreach (string root in PackageRoots(aumid.Substring(0, bang)))
                {
                    string logo = ManifestLogo(Path.Combine(root, "AppxManifest.xml"), appId);
                    if (logo == null) continue;
                    file = BestLogoFile(Path.Combine(root, logo), pixels);
                    if (file != null) break;
                }
                if (file == null) return null;

                BitmapImage image = new BitmapImage();
                image.BeginInit();
                image.CacheOption = BitmapCacheOption.OnLoad;    // do not hold the file open
                image.DecodePixelWidth = pixels;
                image.UriSource = new Uri(file);
                image.EndInit();
                image.Freeze();
                return image;
            }
            catch (Exception ex)
            {
                Log.Warn("launcher", "no logo for " + aumid + ": " + ex.Message);
                return null;
            }
        }

        private const int ERROR_SUCCESS = 0;
        private const int ERROR_INSUFFICIENT_BUFFER = 122;

        [DllImport("kernel32.dll", CharSet = CharSet.Unicode)]
        private static extern int GetPackagesByPackageFamily(string family, ref uint count, IntPtr fullNames,
                                                             ref uint bufferLength, IntPtr buffer);

        [DllImport("kernel32.dll", CharSet = CharSet.Unicode)]
        private static extern int GetPackagePathByFullName(string fullName, ref uint length, StringBuilder path);

        /// <summary>
        /// The folders the family's packages are installed in, for this user.
        /// Asked of the package API: the app repository's Families key, read
        /// here before, is missing on current Windows builds, and every Store
        /// app came out without a logo.
        /// </summary>
        internal static List<string> PackageRoots(string family)
        {
            List<string> roots = new List<string>();
            uint count = 0, length = 0;
            int rc = GetPackagesByPackageFamily(family, ref count, IntPtr.Zero, ref length, IntPtr.Zero);
            if (rc != ERROR_INSUFFICIENT_BUFFER || count == 0 || length == 0) return roots;

            IntPtr names = Marshal.AllocHGlobal((int)count * IntPtr.Size);
            IntPtr buffer = Marshal.AllocHGlobal((int)length * 2);
            try
            {
                if (GetPackagesByPackageFamily(family, ref count, names, ref length, buffer) != ERROR_SUCCESS) return roots;
                for (int i = 0; i < count; i++)
                {
                    string fullName = Marshal.PtrToStringUni(Marshal.ReadIntPtr(names, i * IntPtr.Size));
                    if (string.IsNullOrEmpty(fullName)) continue;
                    StringBuilder path = new StringBuilder(1024);
                    uint size = (uint)path.Capacity;
                    if (GetPackagePathByFullName(fullName, ref size, path) != ERROR_SUCCESS) continue;
                    string root = path.ToString();
                    if (!Directory.Exists(root)) continue;
                    // The app's own package before its resource packages.
                    if (fullName.IndexOf("_neutral_", StringComparison.OrdinalIgnoreCase) >= 0 &&
                        fullName.IndexOf("_split.", StringComparison.OrdinalIgnoreCase) >= 0) roots.Add(root);
                    else roots.Insert(0, root);
                }
            }
            finally
            {
                Marshal.FreeHGlobal(buffer);
                Marshal.FreeHGlobal(names);
            }
            return roots;
        }

        private static string ManifestLogo(string manifest, string appId)
        {
            if (!File.Exists(manifest)) return null;
            XmlDocument doc = new XmlDocument();
            doc.XmlResolver = null;
            doc.Load(manifest);
            foreach (XmlElement app in doc.GetElementsByTagName("*"))
            {
                if (app.LocalName != "Application" || app.GetAttribute("Id") != appId) continue;
                foreach (XmlNode child in app.ChildNodes)
                {
                    XmlElement visual = child as XmlElement;
                    if (visual == null || visual.LocalName != "VisualElements") continue;
                    foreach (string name in new string[] { "Square44x44Logo", "Square30x30Logo", "SmallLogo", "Square150x150Logo" })
                    {
                        string logo = visual.GetAttribute(name);
                        if (!string.IsNullOrEmpty(logo)) return logo;
                    }
                }
            }
            return null;
        }

        /// <summary>
        /// "Assets\Logo.png" exists on disk as Logo.targetsize-48_altform-unplated.png,
        /// Logo.scale-200.png and so on. Unplated is what the taskbar draws -
        /// the bare logo rather than one sitting on a coloured square - and the
        /// size nearest above what is needed keeps it sharp.
        /// </summary>
        internal static string BestLogoFile(string logo, int pixels)
        {
            string dir = Path.GetDirectoryName(logo);
            string stem = Path.GetFileNameWithoutExtension(logo);
            string ext = Path.GetExtension(logo);
            if (!Directory.Exists(dir)) return null;

            string best = null;
            int bestScore = int.MinValue;
            foreach (string file in Directory.GetFiles(dir, stem + ".*" + ext))
            {
                string q = Path.GetFileNameWithoutExtension(file).Substring(stem.Length).ToLowerInvariant();
                if (q.Contains("contrast-") || q.Contains("lightunplated")) continue;
                int score = 0;
                int size = Qualifier(q, "targetsize-");
                if (size > 0)
                {
                    score = 1000 - (size >= pixels ? size - pixels : (pixels - size) * 4);
                    if (q.Contains("altform-unplated")) score += 2000;
                }
                else
                {
                    int scale = Qualifier(q, "scale-");
                    if (scale > 0) score = 500 - Math.Abs(scale * 44 / 100 - pixels);
                }
                if (score > bestScore)
                {
                    bestScore = score;
                    best = file;
                }
            }
            if (best == null && File.Exists(logo)) best = logo;
            return best;
        }

        private static int Qualifier(string qualifiers, string name)
        {
            int at = qualifiers.IndexOf(name, StringComparison.Ordinal);
            if (at < 0) return 0;
            at += name.Length;
            int end = at;
            while (end < qualifiers.Length && char.IsDigit(qualifiers[end])) end++;
            int value;
            return int.TryParse(qualifiers.Substring(at, end - at), out value) ? value : 0;
        }

        /// <summary>
        /// A shortcut's icon, read from what it points at by this process's
        /// 64-bit paths. Left to the shell, a shortcut to a program in System32
        /// is looked up in SysWOW64, where most have no copy, and comes back as
        /// a blank page. Zero when the shortcut has neither an icon nor a file.
        /// </summary>
        private static IntPtr ShortcutIcon(string lnk)
        {
            object link = new ShellLink();
            try
            {
                ((System.Runtime.InteropServices.ComTypes.IPersistFile)link).Load(lnk, 0);
                IShellLinkW shellLink = (IShellLinkW)link;

                StringBuilder iconPath = new StringBuilder(1024);
                int index;
                shellLink.GetIconLocation(iconPath, iconPath.Capacity, out index);
                if (iconPath.Length > 0)
                {
                    IntPtr large, small;
                    if (Native.ExtractIconEx(NativePath(iconPath.ToString()), index, out large, out small, 1) > 0)
                    {
                        if (small != IntPtr.Zero) Native.DestroyIcon(small);
                        if (large != IntPtr.Zero) return large;
                    }
                }

                StringBuilder target = new StringBuilder(1024);
                shellLink.GetPath(target, target.Capacity, IntPtr.Zero, SLGP_RAWPATH);
                return target.Length > 0 ? FileIcon(NativePath(target.ToString())) : IntPtr.Zero;
            }
            finally
            {
                Release(link);
            }
        }

        /// <summary>
        /// A path as a 64-bit process would see it, readable from this 32-bit
        /// one: System32 through Sysnative, and %ProgramFiles% as the 64-bit
        /// folder rather than the x86 one the variable means in here.
        /// </summary>
        internal static string NativePath(string path)
        {
            if (string.IsNullOrEmpty(path) || Environment.Is64BitProcess || !Environment.Is64BitOperatingSystem) return path;
            string p = ReplaceStart(path, "%ProgramFiles%", Environment.GetEnvironmentVariable("ProgramW6432"));
            p = ReplaceStart(p, "%CommonProgramFiles%", Environment.GetEnvironmentVariable("CommonProgramW6432"));
            p = Environment.ExpandEnvironmentVariables(p);
            string windir = Environment.GetEnvironmentVariable("windir") ?? @"C:\Windows";
            return ReplaceStart(p, Path.Combine(windir, "System32"), Path.Combine(windir, "Sysnative"));
        }

        private static string ReplaceStart(string text, string prefix, string with)
        {
            if (string.IsNullOrEmpty(with) || !text.StartsWith(prefix, StringComparison.OrdinalIgnoreCase)) return text;
            if (text.Length > prefix.Length && text[prefix.Length] != '\\') return text;
            return with + text.Substring(prefix.Length);
        }
    }
}
