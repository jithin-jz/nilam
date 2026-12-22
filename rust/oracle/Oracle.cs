using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Text;
using System.Windows;

// The reference the Rust port is held to. `build.cmd oracle` compiles this file
// together with the app's own sources, the same way the tests are built, so what
// it prints is what the shipped C# does on the .NET Framework it ships on.
//
// `Oracle.exe <function>` reads one call per line from standard input, fields
// separated by tabs, and prints one result line per call. Everything outside
// printable ASCII is written \uXXXX in both directions, so no console code page
// can change a result. \N is null. crates\nilam-oracle speaks the same protocol.
namespace Nilam.Verification
{
    internal static class Oracle
    {
        private static readonly CultureInfo Inv = CultureInfo.InvariantCulture;

        [STAThread]
        private static int Main(string[] args)
        {
            if (args.Length != 1) { Console.Error.WriteLine("usage: Oracle <function>"); return 2; }
            Func<string[], string> f = Find(args[0]);
            if (f == null) { Console.Error.WriteLine("unknown function: " + args[0]); return 2; }

            using (Stream stdin = Console.OpenStandardInput())
            using (Stream stdout = Console.OpenStandardOutput())
            using (StreamReader input = new StreamReader(stdin, Encoding.ASCII))
            using (StreamWriter output = new StreamWriter(stdout, Encoding.ASCII))
            {
                output.NewLine = "\n";
                string line;
                while ((line = input.ReadLine()) != null)
                {
                    string[] raw = line.Split('\t');
                    string[] fields = new string[raw.Length];
                    for (int i = 0; i < raw.Length; i++) fields[i] = Unescape(raw[i]);
                    string result;
                    try { result = f(fields); }
                    // The app catches Exception wherever these are called, so
                    // that it failed is the behaviour; which type is not.
                    catch (Exception) { result = "!error"; }
                    output.WriteLine(result);
                }
            }
            return 0;
        }

        private static Func<string[], string> Find(string name)
        {
            switch (name)
            {
                case "semver-tag": return delegate(string[] a) { return Esc(SemVer.FromTag(a[0])); };
                case "semver-newer": return delegate(string[] a) { return Bool(SemVer.IsNewer(a[0], a[1])); };
                case "snap": return delegate(string[] a) { return Num(LayoutPlanner.Snap(D(a[0]))); };
                case "plan": return PlanCall;
                case "fit": return delegate(string[] a) { return Show(LayoutPlanner.Fit(R(a[0]), R(a[1]), Areas(a[2]))); };
                case "place": return PlaceCall;
                case "clock": return ClockCall;
                case "time": return TimeCall;
                case "day": return DayCall;
                case "pieces": return PiecesCall;
                case "settings": return delegate(string[] a) { return Esc(Settings.FromJson(a[0]).ToJson()); };
                case "weather": return WeatherCall;
                case "geo": return GeoCall;
                case "layout-file": return delegate(string[] a) { return LayoutCall(a[0], true); };
                case "layout-read": return delegate(string[] a) { return LayoutCall(a[0], false); };
                case "words": return WordsCall;
                case "collapse": return delegate(string[] a) { return Esc(AppMatcher.Collapse(a[0])); };
                case "score": return delegate(string[] a) { return Int(AppMatcher.Score(App(a[0]), AppMatcher.Normalise(a[1]))); };
                case "rank": return RankCall;
                case "dedupe": return DedupeCall;
                case "packaged": return delegate(string[] a) { return Bool(AppMatcher.IsPackagedId(a[0])); };
                case "apps-folder": return delegate(string[] a) { return Esc(AppMatcher.AppsFolderId(a[0], a[1])); };
                case "known-folder": return delegate(string[] a) { return Esc(AppScanner.KnownFolderPath(a[0])); };
                case "launches": return LaunchesCall;
                // The address is put together inline in Launcher.Refresh.
                case "web-search": return delegate(string[] a) { return Esc("https://www.google.com/search?q=" + Uri.EscapeDataString(AppMatcher.Collapse(a[0]))); };
                case "counts-as-open": return CountsCall;
                case "shell-surface": return delegate(string[] a) { return Bool(TaskbarRules.IsShellSurface(a[0], a[1])); };
                case "battery-status": return BatteryCall;
                case "age": return delegate(string[] a) { return WeatherCard.AgeText(TimeSpan.FromTicks(long.Parse(a[0], Inv))); };
                case "fahrenheit": return delegate(string[] a) { return Bool(!new RegionInfo(a[0]).IsMetric); };
                case "chars": return CharsCall;
                case "brightness-percent": return delegate(string[] a) { return Int(BrightnessMath.ToPercent(uint.Parse(a[0], Inv), uint.Parse(a[1], Inv))); };
                case "brightness-level": return delegate(string[] a) { return BrightnessMath.ToLevel(int.Parse(a[0], Inv), uint.Parse(a[1], Inv)).ToString(Inv); };
                case "brightness-nearest": return NearestCall;
                case "monitor-key": return delegate(string[] a) { return Esc(BrightnessMath.InstanceKey(a[0])); };
                case "monitor-name": return delegate(string[] a) { return Esc(BrightnessMath.DecodeName(a[0] == null ? null : a[0].Select(c => (ushort)c).ToArray())); };
                case "display-number": return delegate(string[] a) { return Int(Native.DisplayNumber(a[0])); };
                case "palette": return PaletteCall;
                default: return null;
            }
        }

        // ---- calls ----------------------------------------------------------
        private static string PlanCall(string[] a)
        {
            string[] names = a[1].Length == 0 ? new string[0] : a[1].Split(',');
            LayoutPlan p = LayoutPlanner.Plan(R(a[0]), names);
            StringBuilder sb = new StringBuilder(Num(p.BannerMaxTextWidth));
            foreach (string n in names) sb.Append('\t').Append(n).Append('=').Append(Show(p.Cards[n]));
            return sb.ToString();
        }

        private static string PlaceCall(string[] a)
        {
            Point2? dragged = null;
            if (a[0] != null)
            {
                string[] p = a[0].Split(',');
                dragged = new Point2(D(p[0]), D(p[1]));
            }
            return Show(LayoutPlanner.Place(dragged, R(a[1]), Areas(a[2])));
        }

        /// <summary>One field per step: a,now,hasTimeline,duration,position,positionAt,playing,track | t,now | s,target.</summary>
        private static string ClockCall(string[] a)
        {
            PlaybackClock clock = new PlaybackClock();
            StringBuilder sb = new StringBuilder();
            foreach (string step in a)
            {
                string[] p = step.Split(',');
                if (p[0] == "t") clock.Touch(Utc(p[1]));
                else if (p[0] == "s") clock.SeekTo(D(p[1]));
                else
                {
                    PlaybackState s = new PlaybackState();
                    s.HasTimeline = p[2] == "1";
                    s.DurationSeconds = D(p[3]);
                    s.PositionSeconds = D(p[4]);
                    s.PositionAtUtc = Utc(p[5]);
                    s.Playing = p[6] == "1";
                    s.TrackKey = p[7] == "-" ? null : p[7];
                    sb.Append(Num(clock.Advance(Utc(p[1]), s))).Append('@');
                }
                sb.Append(Num(clock.Seconds)).Append(' ');
            }
            return sb.ToString().TrimEnd();
        }

        private static string TimeCall(string[] a)
        {
            CultureInfo c = new CultureInfo(a[0], false);
            ClockChoice choice = a[2] == "12" ? ClockChoice.Hour12 : a[2] == "24" ? ClockChoice.Hour24 : ClockChoice.Auto;
            ClockReading r = TimeText.Format(When(a[1]), choice, c);
            return Bool(TimeText.Uses24Hour(choice, c)) + "\t" + Esc(r.Time) + "\t" + Esc(r.AmPm);
        }

        private static string DayCall(string[] a)
        {
            CultureInfo c = new CultureInfo(a[0], false);
            DateTime now = When(a[1]);
            // The clock card's two lines are formatted inline in ClockCard.Tick.
            return Esc(BannerText.DayName(now, c)) + "\t" + Esc(now.ToString("dddd", c)) + "\t" +
                   Esc(c.TextInfo.ToUpper(now.ToString("dd MMM yyyy", c)));
        }

        private static string PiecesCall(string[] a)
        {
            bool tracked;
            List<string> pieces = BannerText.Pieces(a[0], out tracked);
            return Bool(tracked) + Join(pieces);
        }

        private static string WeatherCall(string[] a)
        {
            WeatherReading r = Weather.Parse(a[0]);
            return Int(r.Temp) + "\t" + Int(r.High) + "\t" + Int(r.Low) + "\t" + Bool(r.IsDay) + "\t" +
                   Esc(r.Description) + "\t" + Esc(r.Glyph);
        }

        private static string GeoCall(string[] a)
        {
            StringBuilder sb = new StringBuilder();
            List<GeoPlace> places = Weather.ParseSearch(a[0]);
            sb.Append(Int(places.Count));
            foreach (GeoPlace p in places)
            {
                sb.Append('\t').Append(Esc(p.Name)).Append('|').Append(Esc(p.Region)).Append('|').Append(Esc(p.Country))
                  .Append('|').Append(Num(p.Lat)).Append('|').Append(Num(p.Lon)).Append('|').Append(Esc(p.Label));
            }
            return sb.ToString();
        }

        /// <summary>What a layout.json turns into: the file that would be written back, or the exact positions.</summary>
        private static string LayoutCall(string text, bool written)
        {
            string dir = Path.Combine(Path.GetTempPath(), "nilam-oracle-" + Guid.NewGuid().ToString("N"));
            try
            {
                Store store = new Store(dir, new string[0]);
                string file = Path.Combine(dir, "layout.json");
                File.WriteAllText(file, text, new UTF8Encoding(false));
                store.LoadLayout();
                if (!written)
                {
                    StringBuilder sb = new StringBuilder(Bool(store.Locked));
                    foreach (KeyValuePair<string, Point2> kv in store.Layout)
                    {
                        sb.Append('\t').Append(Esc(kv.Key)).Append('=').Append(Num(kv.Value.Left)).Append(',').Append(Num(kv.Value.Top));
                    }
                    return sb.ToString();
                }
                store.SaveLayout();
                return Esc(File.ReadAllText(file));
            }
            finally
            {
                Directory.Delete(dir, true);
            }
        }

        private static string WordsCall(string[] a)
        {
            AppEntry e = App(a[0]);
            return Esc(e.Lower) + "\t" + Esc(e.Initials) + "\t" + Bool(e.Noise) + Join(e.Words);
        }

        /// <summary>query, max, then name=launches per app.</summary>
        private static string RankCall(string[] a)
        {
            List<AppEntry> apps = new List<AppEntry>();
            Dictionary<string, int> launches = new Dictionary<string, int>(StringComparer.OrdinalIgnoreCase);
            for (int i = 2; i < a.Length; i++)
            {
                int eq = a[i].LastIndexOf('=');
                AppEntry e = App(a[i].Substring(0, eq));
                apps.Add(e);
                int n = int.Parse(a[i].Substring(eq + 1), Inv);
                if (n > 0) launches[e.Key] = n;
            }
            List<string> names = new List<string>();
            foreach (AppEntry e in AppMatcher.Rank(apps, a[0], launches, int.Parse(a[1], Inv))) names.Add(e.Name);
            return Int(names.Count) + Join(names);
        }

        private static string DedupeCall(string[] a)
        {
            List<AppEntry> apps = new List<AppEntry>();
            foreach (string n in a) apps.Add(App(n));
            List<string> names = new List<string>();
            foreach (AppEntry e in AppMatcher.Dedupe(apps)) names.Add(e.Name);
            return Int(names.Count) + Join(names);
        }

        /// <summary>launcher.json, null for none, then keys to count: the counts that were read, and the file written.</summary>
        private static string LaunchesCall(string[] a)
        {
            string dir = Path.Combine(Path.GetTempPath(), "nilam-oracle-" + Guid.NewGuid().ToString("N"));
            try
            {
                Store store = new Store(dir, new string[0]);
                string file = Path.Combine(dir, "launcher.json");
                if (a[0] != null) File.WriteAllText(file, a[0], new UTF8Encoding(false));
                StringBuilder sb = new StringBuilder(Int(store.Launches.Count));
                foreach (KeyValuePair<string, int> kv in store.Launches) sb.Append('\t').Append(Esc(kv.Key)).Append('=').Append(Int(kv.Value));
                for (int i = 1; i < a.Length; i++) store.CountLaunch(a[i]);
                if (a.Length > 1) sb.Append('\t').Append(Esc(File.ReadAllText(file)));
                return sb.ToString();
            }
            finally
            {
                Directory.Delete(dir, true);
            }
        }

        private static string CountsCall(string[] a)
        {
            WindowFacts f = new WindowFacts();
            f.Style = unchecked((int)Convert.ToUInt32(a[0], 16));
            f.ExStyle = unchecked((int)Convert.ToUInt32(a[1], 16));
            f.Width = int.Parse(a[2], Inv);
            f.Height = int.Parse(a[3], Inv);
            f.ClassName = a[4];
            return Bool(TaskbarRules.CountsAsOpen(f));
        }

        /// <summary>
        /// The character rules the search relies on, for every UTF-16 unit:
        /// runs for the yes/no questions, one entry per unit that changes case.
        /// Fields after the first are ranges to leave out.
        /// </summary>
        private static string CharsCall(string[] a)
        {
            StringBuilder sb = new StringBuilder();
            int start = -1;
            for (int i = 0; i <= 0x10000; i++)
            {
                bool yes = i < 0x10000 && !Skipped(a, i) && (a[0] == "letter-or-digit" ? char.IsLetterOrDigit((char)i)
                                         : a[0] == "white-space" ? char.IsWhiteSpace((char)i)
                                         : false);
                if (a[0] == "lower" || a[0] == "upper")
                {
                    if (i == 0x10000 || char.IsSurrogate((char)i)) continue;
                    string s = ((char)i).ToString();
                    string t = a[0] == "lower" ? s.ToLowerInvariant() : s.ToUpperInvariant();
                    if (t == s) continue;
                    sb.Append(i.ToString("X4", Inv)).Append('>');
                    foreach (char c in t) sb.Append(((int)c).ToString("X4", Inv));
                    sb.Append(' ');
                    continue;
                }
                if (yes && start < 0) start = i;
                else if (!yes && start >= 0)
                {
                    sb.Append(start.ToString("X4", Inv)).Append('-').Append((i - 1).ToString("X4", Inv)).Append(' ');
                    start = -1;
                }
            }
            return sb.ToString().TrimEnd();
        }

        private static bool Skipped(string[] a, int unit)
        {
            for (int i = 1; i < a.Length; i++)
            {
                if (unit >= Convert.ToInt32(a[i].Substring(0, 4), 16) && unit <= Convert.ToInt32(a[i].Substring(5), 16)) return true;
            }
            return false;
        }

        private static string BatteryCall(string[] a)
        {
            StatsSnapshot s = new StatsSnapshot();
            s.BatteryPercent = int.Parse(a[0], Inv);
            s.OnMains = a[1] == "1";
            s.Charging = a[2] == "1";
            return Stats.BatteryStatus(s);
        }

        // ---- fields ---------------------------------------------------------
        private static AppEntry App(string name) { return new AppEntry(name, AppKind.Shortcut, name, null); }
        private static double D(string s) { return double.Parse(s, NumberStyles.Float, Inv); }
        private static DateTime Utc(string milliseconds)
        {
            return new DateTime(2026, 1, 1, 0, 0, 0, DateTimeKind.Utc).AddTicks(long.Parse(milliseconds, Inv) * TimeSpan.TicksPerMillisecond);
        }
        private static string NearestCall(string[] a)
        {
            byte[] levels = a[1] == null ? null : a[1].Split(',').Where(s => s.Length > 0).Select(s => byte.Parse(s, Inv)).ToArray();
            return Int(BrightnessMath.Nearest(levels, int.Parse(a[0], Inv)));
        }

        /// <summary>Every colour of the settings window, by name.</summary>
        private static string PaletteCall(string[] a)
        {
            System.Windows.Media.Color? accent = null;
            if (a[1] != null) accent = (System.Windows.Media.Color)System.Windows.Media.ColorConverter.ConvertFromString("#" + a[1]);
            DialogTheme t = DialogTheme.Make(a[0] == "1", false, accent);
            return string.Join(" ", t.Tokens.OrderBy(kv => kv.Key, StringComparer.Ordinal).Select(kv => kv.Key + "=" + kv.Value).ToArray());
        }

        private static DateTime When(string s) { return DateTime.ParseExact(s, "yyyy-MM-dd HH:mm:ss", Inv); }

        private static Rect R(string s)
        {
            string[] p = s.Split(',');
            return new Rect(D(p[0]), D(p[1]), D(p[2]), D(p[3]));
        }

        private static List<Rect> Areas(string s)
        {
            List<Rect> list = new List<Rect>();
            if (s.Length > 0) foreach (string one in s.Split(';')) list.Add(R(one));
            return list;
        }

        private static string Show(Rect r)
        {
            return Num(r.Left) + "," + Num(r.Top) + "," + Num(r.Width) + "," + Num(r.Height);
        }

        private static string Bool(bool b) { return b ? "1" : "0"; }
        private static string Int(int i) { return i.ToString(Inv); }

        /// <summary>Whole numbers as such, anything else as its 64 bits: exact, whatever formats it.</summary>
        private static string Num(double d)
        {
            long bits = BitConverter.DoubleToInt64Bits(d);
            if (Math.Abs(d) < 1e15 && Math.Floor(d) == d && bits != long.MinValue) return ((long)d).ToString(Inv);
            return "x" + bits.ToString("x16", Inv);
        }

        private static string Join(IEnumerable<string> items)
        {
            StringBuilder sb = new StringBuilder();
            foreach (string s in items) sb.Append('\t').Append(Esc(s));
            return sb.ToString();
        }

        private static string Esc(string s)
        {
            if (s == null) return "\\N";
            StringBuilder sb = new StringBuilder(s.Length);
            foreach (char c in s)
            {
                if (c >= ' ' && c < 127 && c != '\\' && c != '|') sb.Append(c);
                else sb.Append("\\u").Append(((int)c).ToString("x4", Inv));
            }
            return sb.ToString();
        }

        private static string Unescape(string s)
        {
            if (s == "\\N") return null;
            if (s.IndexOf('\\') < 0) return s;
            StringBuilder sb = new StringBuilder(s.Length);
            for (int i = 0; i < s.Length; i++)
            {
                if (s[i] == '\\' && i + 5 < s.Length && s[i + 1] == 'u')
                {
                    sb.Append((char)int.Parse(s.Substring(i + 2, 4), NumberStyles.HexNumber, Inv));
                    i += 5;
                }
                else sb.Append(s[i]);
            }
            return sb.ToString();
        }
    }
}
