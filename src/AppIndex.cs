using System;
using System.Collections.Generic;
using System.IO;
using System.Reflection;
using System.Text;
using System.Text.RegularExpressions;

namespace Nilam
{
    internal enum AppKind
    {
        /// <summary>A .lnk, .url or .appref-ms file in a Start menu folder.</summary>
        Shortcut,
        /// <summary>A Store or MSIX app, started by its AppUserModelID.</summary>
        Packaged,
        /// <summary>A program the Start menu lists without a shortcut file (Magnifier, say).</summary>
        Program
    }

    /// <summary>One thing the launcher can start.</summary>
    internal class AppEntry
    {
        internal readonly string Name;
        internal readonly AppKind Kind;
        /// <summary>The shortcut or exe path, or the AppUserModelID.</summary>
        internal readonly string Target;
        /// <summary>The item's name inside shell:AppsFolder, for its icon; null for a shortcut.</summary>
        internal readonly string ShellId;
        /// <summary>Uninstallers and the like, hidden unless the search asks for them.</summary>
        internal readonly bool Noise;
        /// <summary>A shortcut whose own icon is shown instead of the app's; null for none.</summary>
        internal readonly string IconShortcut;

        // Lower-cased once, here, rather than on every keystroke.
        internal readonly string Lower;
        internal readonly string[] Words;
        internal readonly string Initials;

        internal AppEntry(string name, AppKind kind, string target, string shellId)
            : this(name, kind, target, shellId, null)
        {
        }

        internal AppEntry(string name, AppKind kind, string target, string shellId, string iconShortcut)
        {
            IconShortcut = iconShortcut;
            Name = name;
            Kind = kind;
            Target = target;
            ShellId = shellId;
            Lower = name.ToLowerInvariant();
            Words = AppMatcher.SplitWords(Lower);
            StringBuilder initials = new StringBuilder(Words.Length);
            foreach (string w in Words) initials.Append(w[0]);
            Initials = initials.ToString();
            Noise = AppMatcher.IsNoise(Lower);
        }

        /// <summary>Identifies the entry in the launch counts; stable across scans.</summary>
        internal string Key
        {
            get { return Kind.ToString().ToLowerInvariant() + ":" + Target.ToLowerInvariant(); }
        }
    }

    /// <summary>
    /// How well a name fits what was typed. Pure functions over strings, so the
    /// ranking can be tested without a Start menu.
    /// </summary>
    internal static class AppMatcher
    {
        internal const int NoMatch = -1;

        /// <summary>Each launch adds this much, up to MaxBoostLaunches launches.</summary>
        internal const int BoostPerLaunch = 8;
        internal const int MaxBoostLaunches = 30;


        internal static string[] SplitWords(string lower)
        {
            List<string> words = new List<string>();
            int start = -1;
            for (int i = 0; i <= lower.Length; i++)
            {
                bool part = i < lower.Length && char.IsLetterOrDigit(lower[i]);
                if (part && start < 0) start = i;
                else if (!part && start >= 0)
                {
                    words.Add(lower.Substring(start, i - start));
                    start = -1;
                }
            }
            if (words.Count == 0) words.Add(lower.Length > 0 ? lower : " ");
            return words.ToArray();
        }

        internal static bool IsNoise(string lower)
        {
            return lower.Contains("uninstall") || lower.StartsWith("uninst", StringComparison.Ordinal);
        }

        /// <summary>Lower case, trimmed, runs of spaces made single.</summary>
        internal static string Normalise(string query)
        {
            return Collapse(query).ToLowerInvariant();
        }

        /// <summary>
        /// Trimmed, with every run of white space - tabs and line breaks
        /// from a paste included - made one space.
        /// </summary>
        internal static string Collapse(string text)
        {
            if (text == null) return "";
            return string.Join(" ", text.Split((char[])null, StringSplitOptions.RemoveEmptyEntries));
        }

        /// <summary>
        /// Higher is better; NoMatch when the name does not fit at all. The
        /// query must already be normalised.
        /// </summary>
        internal static int Score(AppEntry app, string q)
        {
            if (q.Length == 0) return NoMatch;
            string n = app.Lower;

            // Far above the rest, so no number of launches lifts another app
            // over the one whose whole name was typed.
            if (n == q) return 2000;
            if (n.StartsWith(q, StringComparison.Ordinal)) return 900 - Math.Min(50, n.Length - q.Length);

            string[] tokens = q.Split(' ');
            if (tokens.Length == 1)
            {
                for (int i = 0; i < app.Words.Length; i++)
                {
                    if (app.Words[i].StartsWith(q, StringComparison.Ordinal)) return 700 - Math.Min(i, 5) * 10;
                }
            }
            else if (EveryTokenStartsAWord(tokens, app.Words))
            {
                return 650;
            }

            if (q.Length >= 2 && tokens.Length == 1 && app.Initials.StartsWith(q, StringComparison.Ordinal))
            {
                return app.Initials.Length == q.Length ? 620 : 600;
            }

            int at = n.IndexOf(q, StringComparison.Ordinal);
            if (at >= 0) return 400 - Math.Min(at, 50);

            // Letters in order with gaps: "vscd" in "visual studio code". Only
            // from the start of a word and with few letters skipped; anything
            // looser matched "code" to Steps Recorder and Microsoft Edge.
            string compact = q.Replace(" ", "");
            if (compact.Length >= 3)
            {
                int gaps = SubsequenceGaps(n, compact);
                if (gaps >= 0 && gaps <= compact.Length * 4) return 100 + Math.Max(0, 100 - gaps * 3);
            }
            return NoMatch;
        }

        private static bool EveryTokenStartsAWord(string[] tokens, string[] words)
        {
            bool[] used = new bool[words.Length];
            foreach (string t in tokens)
            {
                bool found = false;
                for (int i = 0; i < words.Length; i++)
                {
                    if (used[i] || !words[i].StartsWith(t, StringComparison.Ordinal)) continue;
                    used[i] = true;
                    found = true;
                    break;
                }
                if (!found) return false;
            }
            return true;
        }

        /// <summary>
        /// Characters skipped to find every letter of q in order in n, starting
        /// at the beginning of a word; the fewest over every such start, or -1.
        /// </summary>
        internal static int SubsequenceGaps(string n, string q)
        {
            int best = -1;
            for (int start = 0; start < n.Length; start++)
            {
                if (n[start] != q[0]) continue;
                if (start > 0 && char.IsLetterOrDigit(n[start - 1])) continue;
                int gaps = 0, j = 1;
                for (int i = start + 1; i < n.Length && j < q.Length; i++)
                {
                    if (n[i] == q[j]) j++;
                    else gaps++;
                }
                if (j == q.Length && (best < 0 || gaps < best)) best = gaps;
            }
            return best;
        }

        /// <summary>
        /// The best matches first. Launch counts lift the apps a person
        /// actually uses, enough to reorder close matches but not to put a
        /// loose match above an exact one.
        /// </summary>
        internal static List<AppEntry> Rank(IList<AppEntry> apps, string query, IDictionary<string, int> launches, int max)
        {
            string q = Normalise(query);
            List<KeyValuePair<int, AppEntry>> hits = new List<KeyValuePair<int, AppEntry>>();
            if (q.Length == 0) return new List<AppEntry>();
            bool wantsNoise = q.Contains("unin");

            foreach (AppEntry app in apps)
            {
                if (app.Noise && !wantsNoise) continue;
                int score = Score(app, q);
                if (score == NoMatch) continue;
                int count;
                if (launches != null && launches.TryGetValue(app.Key, out count))
                {
                    score += Math.Min(count, MaxBoostLaunches) * BoostPerLaunch;
                }
                hits.Add(new KeyValuePair<int, AppEntry>(score, app));
            }

            hits.Sort(delegate(KeyValuePair<int, AppEntry> a, KeyValuePair<int, AppEntry> b)
            {
                if (a.Key != b.Key) return b.Key.CompareTo(a.Key);
                if (a.Value.Name.Length != b.Value.Name.Length) return a.Value.Name.Length.CompareTo(b.Value.Name.Length);
                return string.Compare(a.Value.Name, b.Value.Name, StringComparison.OrdinalIgnoreCase);
            });

            List<AppEntry> top = new List<AppEntry>(Math.Min(max, hits.Count));
            for (int i = 0; i < hits.Count && i < max; i++) top.Add(hits[i].Value);
            return top;
        }

        /// <summary>
        /// Keeps the first entry of each name. Callers pass shortcuts first:
        /// they carry the arguments, working folder and taskbar identity the
        /// app's installer chose.
        /// </summary>
        internal static List<AppEntry> Dedupe(IEnumerable<AppEntry> apps)
        {
            // Compared on letters and digits only: the Start menu has both
            // "RecoveryDrive" (a shortcut) and "Recovery Drive" (the program).
            HashSet<string> seen = new HashSet<string>(StringComparer.Ordinal);
            List<AppEntry> kept = new List<AppEntry>();
            foreach (AppEntry app in apps)
            {
                if (seen.Add(string.Concat(app.Words))) kept.Add(app);
            }
            return kept;
        }

        // A package family name is Name_PublisherHash, the hash 13 characters.
        private static readonly Regex Aumid = new Regex(@"^[^\\/!]+_[a-z0-9]{13}![^\\/]+$",
                                                        RegexOptions.IgnoreCase | RegexOptions.CultureInvariant);

        internal static bool IsPackagedId(string shellId)
        {
            return !string.IsNullOrEmpty(shellId) && Aumid.IsMatch(shellId);
        }

        private static readonly string[] AppsFolderPrefixes = {
            @"shell:AppsFolder\", @"shell:::{4234d49b-0245-4df3-b780-3893943456e1}\" };

        /// <summary>
        /// The app id a shortcut such as "explorer.exe shell:AppsFolder\Microsoft.WindowsTerminal_8wekyb3d8bbwe!App"
        /// opens, or null when the shortcut is not one of those. Opening such a
        /// shortcut starts a second Explorer that hands the launch back through
        /// a COM factory, and that has been seen to spawn helpers in a loop.
        /// </summary>
        internal static string AppsFolderId(string target, string arguments)
        {
            if (string.IsNullOrEmpty(target) || arguments == null) return null;
            if (!string.Equals(Path.GetFileName(target.Trim().Trim('"')), "explorer.exe", StringComparison.OrdinalIgnoreCase)) return null;
            string a = arguments.Trim().Trim('"').Trim();
            foreach (string prefix in AppsFolderPrefixes)
            {
                if (a.Length > prefix.Length && a.StartsWith(prefix, StringComparison.OrdinalIgnoreCase))
                {
                    return a.Substring(prefix.Length);
                }
            }
            return null;
        }
    }

    /// <summary>
    /// Finds the apps: the Start menu's shortcut folders, plus what the Start
    /// menu lists that has no shortcut file - Store apps and a few built-in
    /// programs - read from shell:AppsFolder.
    /// </summary>
    internal static class AppScanner
    {
        private static readonly string[] Extensions = { ".lnk", ".url", ".appref-ms" };

        /// <summary>Runs on a background STA thread: the shell's objects need one.</summary>
        internal static List<AppEntry> Scan()
        {
            List<AppEntry> all = new List<AppEntry>();
            foreach (Environment.SpecialFolder root in new Environment.SpecialFolder[] {
                         Environment.SpecialFolder.Programs, Environment.SpecialFolder.CommonPrograms })
            {
                string dir = Environment.GetFolderPath(root);
                if (!string.IsNullOrEmpty(dir)) AddShortcuts(dir, all, 0);
            }
            try
            {
                AddAppsFolder(all);
            }
            catch (Exception ex)
            {
                // Shortcuts alone are still a usable launcher.
                Log.Error("launcher", ex);
            }
            return AppMatcher.Dedupe(all);
        }

        private static void AddShortcuts(string dir, List<AppEntry> into, int depth)
        {
            if (depth > 6) return;
            try
            {
                foreach (string file in Directory.GetFiles(dir))
                {
                    string ext = Path.GetExtension(file);
                    if (Array.FindIndex(Extensions, delegate(string e) { return string.Equals(e, ext, StringComparison.OrdinalIgnoreCase); }) < 0) continue;
                    string name = Path.GetFileNameWithoutExtension(file);
                    if (name.Length == 0) continue;
                    AppEntry entry = FromShortcut(name, file);
                    if (entry != null) into.Add(entry);
                }
                foreach (string sub in Directory.GetDirectories(dir)) AddShortcuts(sub, into, depth + 1);
            }
            catch (UnauthorizedAccessException) { }
            catch (IOException) { }
        }

        /// <summary>
        /// A shortcut that goes through "explorer.exe shell:AppsFolder\..." is
        /// never opened as it is (see AppsFolderId). For a Store app it becomes
        /// that app, started directly, keeping the shortcut's name and icon -
        /// people make these to give an app a custom icon. Anything else it
        /// could point at is left out; the AppsFolder read below lists it.
        /// </summary>
        private static AppEntry FromShortcut(string name, string file)
        {
            if (!file.EndsWith(".lnk", StringComparison.OrdinalIgnoreCase)) return new AppEntry(name, AppKind.Shortcut, file, null);
            string target, arguments;
            if (!ShellLaunch.ReadShortcut(file, out target, out arguments)) return new AppEntry(name, AppKind.Shortcut, file, null);
            string id = AppMatcher.AppsFolderId(target, arguments);
            if (id == null) return new AppEntry(name, AppKind.Shortcut, file, null);
            if (AppMatcher.IsPackagedId(id)) return new AppEntry(name, AppKind.Packaged, id, id, file);
            return null;
        }

        /// <summary>
        /// Late-bound through Shell.Application, the same object PowerShell's
        /// Get-StartApps reads, so no shell interface has to be declared.
        /// </summary>
        private static void AddAppsFolder(List<AppEntry> into)
        {
            Type shellType = Type.GetTypeFromProgID("Shell.Application");
            if (shellType == null) return;
            object shell = Activator.CreateInstance(shellType);
            object folder = null, items = null;
            try
            {
                folder = Call(shell, "NameSpace", "shell:AppsFolder");
                if (folder == null) return;
                items = Call(folder, "Items");
                int count = (int)Get(items, "Count");
                for (int i = 0; i < count; i++)
                {
                    object item = Call(items, "Item", i);
                    if (item == null) continue;
                    string name, id;
                    try
                    {
                        name = Get(item, "Name") as string;
                        id = Get(item, "Path") as string;
                    }
                    finally
                    {
                        Release(item);
                    }
                    if (string.IsNullOrEmpty(name) || string.IsNullOrEmpty(id)) continue;

                    if (AppMatcher.IsPackagedId(id))
                    {
                        into.Add(new AppEntry(name, AppKind.Packaged, id, id));
                        continue;
                    }
                    string exe = KnownFolderPath(id);
                    if (exe != null) into.Add(new AppEntry(name, AppKind.Program, exe, id));
                }
            }
            finally
            {
                Release(items);
                Release(folder);
                Release(shell);
            }
        }

        private static void Release(object com)
        {
            if (com != null && System.Runtime.InteropServices.Marshal.IsComObject(com))
            {
                System.Runtime.InteropServices.Marshal.ReleaseComObject(com);
            }
        }

        private static object Call(object target, string method, params object[] args)
        {
            return target.GetType().InvokeMember(method, BindingFlags.InvokeMethod, null, target, args);
        }

        private static object Get(object target, string property)
        {
            return target.GetType().InvokeMember(property, BindingFlags.GetProperty, null, target, null);
        }

        /// <summary>
        /// "{1AC14E77-...}\magnify.exe" to "C:\Windows\System32\magnify.exe",
        /// for the known folders the Start menu uses this way. The paths are
        /// the 64-bit ones on purpose: Explorer, not this 32-bit process,
        /// starts the program. Null for any other kind of id.
        /// </summary>
        internal static string KnownFolderPath(string id)
        {
            if (id.Length < 40 || id[0] != '{' || id[37] != '}' || id[38] != '\\') return null;
            string folder;
            string windir = Environment.GetEnvironmentVariable("windir") ?? @"C:\Windows";
            switch (id.Substring(1, 36).ToUpperInvariant())
            {
                case "1AC14E77-02E7-4E5D-B744-2EB1AE5198B7": folder = Path.Combine(windir, "System32"); break;
                case "D65231B0-B2F1-4857-A4CE-A8E7C6EA7D27": folder = Path.Combine(windir, "SysWOW64"); break;
                case "F38BF404-1D43-42F2-9305-67DE0B28FC23": folder = windir; break;
                case "6D809377-6AF0-444B-8957-A3773F02200E":
                    folder = Environment.GetEnvironmentVariable("ProgramW6432") ??
                             Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles);
                    break;
                case "7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E":
                    folder = Environment.GetFolderPath(Environment.SpecialFolder.ProgramFilesX86);
                    break;
                default: return null;
            }
            return Path.Combine(folder, id.Substring(39));
        }
    }
}
