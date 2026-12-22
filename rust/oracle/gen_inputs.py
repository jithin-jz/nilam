"""Writes inputs.jsonl: every call the C# original is recorded on.

    python rust/oracle/gen_inputs.py > rust/oracle/inputs.jsonl

One case per function and theme, many calls per case. The random ones come from
a fixed seed, so the file is the same on every run.
"""
import json
import random
import sys

R = random.Random(20261222)
CARDS = ["Clock", "Weather", "Media", "System", "Battery", "Notes", "DayBanner"]
cases = []


def esc(s):
    if s is None:
        return "\\N"
    out = []
    units = s.encode("utf-16-be", "surrogatepass")
    for i in range(0, len(units), 2):
        c = units[i] << 8 | units[i + 1]
        out.append(chr(c) if 32 <= c < 127 and c != 92 else "\\u%04x" % c)
    return "".join(out)


def case(name, function, calls):
    lines = ["\t".join(esc(f) for f in call) for call in calls]
    cases.append({"name": name, "args": [function], "stdin": "\n".join(lines) + "\n"})


def n(v):
    return repr(v) if isinstance(v, float) else str(v)


def rect(*v):
    return ",".join(n(x) for x in v)


# ---- versions ---------------------------------------------------------------
tags = ["v2.0.0", "2.0.0", "V1.2", "vnext", "v", "", None, "  v3.1 ", "v 1", "1.10.0", "1.2.0", "2.0", "banana",
        "<html>404</html>", "2.0.0-beta", "1..2", "99999999999.1", "2147483647", "-1.0", "+3.0", " 1. 2", "v\u0663.0",
        "1.0.0.1", "1,5", "0x10"]
case("semver-tag", "semver-tag", [[t] for t in tags])
case("semver-newer", "semver-newer", [[a, b] for a in tags for b in tags])

# ---- layout -----------------------------------------------------------------
case("snap", "snap", [[n(v)] for v in [0, 4, 12, 20, 28, -4, -12, 3.9, 4.1, 1e6, -0.5, 0.0]]
     + [[n(round(R.uniform(-4000, 4000), 3))] for _ in range(300)])
SCREENS = [(1280, 752), (1280, 672), (1280, 800), (1920, 1040), (1920, 1080), (1536, 816), (1366, 728), (2560, 1400),
           (3840, 2112), (1080, 1880), (1024, 720), (800, 560), (640, 440), (320, 200), (100, 100), (3440, 1400),
           (1706.6666, 1018.6666), (1097.1428, 617.1428)]
plans = []
for w, h in SCREENS:
    for l, t in [(0, 0), (48, 0), (0, 48), (-1920, 120), (1280, -300)]:
        plans.append([rect(l, t, w, h), ",".join(CARDS)])
for _ in range(400):
    w, h = R.choice(SCREENS)
    plans.append([rect(R.randrange(-3000, 3000), R.randrange(-2000, 2000), w, h),
                  ",".join(c for c in CARDS if R.random() < 0.7)])
for _ in range(200):
    names = CARDS[:]
    R.shuffle(names)
    plans.append([rect(0, 0, R.randrange(200, 4000), R.randrange(150, 2400)), ",".join(names[:R.randrange(0, 8)])])
case("plan", "plan", plans)

AREAS = ["0,0,1280,752", "0,0,1280,752;1280,0,1920,1040", "-1920,-200,1920,1040;0,0,1280,752", "", "0,0,100,100"]
HOME = "904,32,160,160"
fits, places = [], []
for a in AREAS:
    for _ in range(80):
        w, h = R.choice([(160, 160), (336, 160), (760, 92)])
        card = rect(R.randrange(-2400, 3400), R.randrange(-600, 1400), w, h)
        fits.append([card, HOME, a])
        places.append([rect(R.randrange(-2400, 3400), R.randrange(-600, 1400)), HOME, a])
    places.append([None, HOME, a])
    # Exactly half on, and just touching: the edges of the rule.
    fits += [["-80,0,160,160", HOME, a], ["-81,0,160,160", HOME, a], ["-160,0,160,160", HOME, a],
             ["1200,0,160,160", HOME, a], ["1280,752,160,160", HOME, a]]
case("fit", "fit", fits)
case("place", "place", places)

# ---- playback ---------------------------------------------------------------
clocks = [
    ["a,0,1,200,0,0,1,x"] + ["a,%d,1,200,0,0,1,x" % (i * 1000) for i in range(1, 9)],
    ["a,0,1,200,0,0,1,x", "a,5000,1,200,0,0,1,x", "a,9000,1,200,0,0,0,x", "a,60000,1,200,0,0,0,x", "a,61000,1,200,0,0,1,x"],
    ["a,0,1,200,10,0,1,x", "a,1000,1,200,50,900,1,x", "a,2000,1,200,50.7,900,1,x", "a,3000,1,200,50.75,900,1,x"],
    ["a,0,1,200,10,0,1,x", "a,1000,1,180,3,500,1,y", "a,2000,1,180,3,500,1,-"],
    ["a,0,0,0,0,0,1,x", "a,1000,1,0,5,0,1,x", "a,2000,1,-3,5,0,1,x"],
    ["a,0,1,10,9,0,1,x", "a,5000,1,10,9,0,1,x"],
    ["a,0,1,100,5,0,1,x", "s,60", "a,1000,1,100,5,0,1,x", "s,-4", "a,2000,1,100,5,0,0,x"],
    ["a,0,1,100,5,0,1,x", "t,30000", "a,31000,1,100,5,0,1,x"],
    ["a,1000,1,100,5,9000,1,x", "a,500,1,100,5,9000,1,x"],
]
for _ in range(250):
    now, steps, pos, stamp = 0, [], 0, 0
    dur = R.choice([30, 187.36, 214.866, 3600])
    for _ in range(R.randrange(3, 14)):
        now += R.choice([1000, 1000, 1003, 250, 17, 60000])
        k = R.random()
        if k < 0.1:
            steps.append("t,%d" % now)
        elif k < 0.2:
            steps.append("s,%s" % n(round(R.uniform(-5, dur + 5), 3)))
        else:
            if R.random() < 0.3:
                pos, stamp = round(R.uniform(0, dur), 3), now - R.randrange(0, 900)
            steps.append("a,%d,%d,%s,%s,%d,%d,%s" % (now, R.random() < 0.95, n(dur), n(pos), stamp, R.random() < 0.7, R.choice("xxxxy")))
    clocks.append(steps)
case("clock", "clock", clocks)

# ---- cultures ---------------------------------------------------------------
CULTURES = """en-US en-GB en-IN en-AU en-CA en-ZA en-NZ en-IE hi-IN ml-IN ta-IN te-IN kn-IN mr-IN bn-IN gu-IN pa-IN or-IN as-IN
ur-PK ur-IN ne-NP si-LK de-DE de-AT de-CH fr-FR fr-CA fr-CH it-IT es-ES es-MX es-US pt-BR pt-PT nl-NL nl-BE sv-SE nb-NO nn-NO
da-DK fi-FI is-IS et-EE lv-LV lt-LT pl-PL cs-CZ sk-SK sl-SI hr-HR sr-Latn-RS sr-Cyrl-RS bg-BG mk-MK ro-RO hu-HU el-GR ru-RU
uk-UA be-BY tr-TR az-Latn-AZ kk-KZ uz-Latn-UZ ky-KG ka-GE hy-AM he-IL ar-SA ar-EG ar-AE ar-MA fa-IR ps-AF ku-Arab-IQ th-TH
vi-VN id-ID ms-MY fil-PH km-KH lo-LA my-MM ja-JP ko-KR zh-CN zh-TW zh-HK zh-SG mn-MN bo-CN am-ET sw-KE zu-ZA af-ZA sq-AL
eu-ES ca-ES gl-ES cy-GB ga-IE mt-MT lb-LU""".split()
TIMES = ["2026-12-22 00:00:00", "2026-12-22 08:05:59", "2026-12-22 12:00:00", "2026-12-22 12:30:01", "2026-12-22 20:23:00",
         "2026-12-22 23:59:59", "2026-12-22 11:07:00"]
case("time", "time", [[c, t, ch] for c in CULTURES for t in TIMES for ch in ("auto", "12", "24")])
DAYS = ["2026-%02d-%02d 09:00:00" % (m, d) for m, d in
        [(1, 1), (2, 2), (3, 3), (4, 8), (5, 14), (6, 19), (7, 25), (8, 30), (9, 7), (10, 13), (11, 11), (12, 24)]]
case("day", "day", [[c, d] for c in CULTURES for d in DAYS])

WORDS = ["TUESDAY", "", None, "\u0412\u0422\u041e\u0420\u041d\u0418\u041a", "\u706b\u66dc\u65e5", "\ud654\uc694\uc77c",
         "\u0d1a\u0d4a\u0d35\u0d4d\u0d35", "\u0627\u0644\u062b\u0644\u0627\u062b\u0627\u0621", "\u05d9\u05d5\u05dd",
         "\u0e27\u0e31\u0e19", "E\u0301A", "\u0301A", "A\u0301\u0302B", "\U0001F600A", "\u10d0\u10d1",
         "\u30ab\u3099", "\u304b\u309a\u304d", "\u0301", "A\u200dB", "\u200d\u0301", "\u0301\u0302", "\t\u0301", "\u0483A", "A\u0488",
         "\u4e8c\u3001", "a b", "\u058fA", "\u0590", "\u1ea0", "\u00c9T\u00c9", "\u0130\u0131", "\ufeffA", "\u302aA"]
case("pieces", "pieces", [[w] for w in WORDS])

# ---- characters -------------------------------------------------------------
# .NET Framework's table of letters is Unicode 8, from 2015. The port's is newer
# and knows the letters added since; every other unit must agree.
NEWER_LETTERS = """0560-0560 0588-0588 05EF-05EF 0860-086A 0870-0887 0889-088E 08B5-08C9 09FC-09FC 0C5D-0C5D 0C80-0C80 0CDD-0CDD
0D04-0D04 0D54-0D56 0E86-0E86 0E89-0E89 0E8C-0E8C 0E8E-0E93 0E98-0E98 0EA0-0EA0 0EA8-0EA9 0EAC-0EAC 170D-170D 171F-171F 1878-1878
1885-1886 1B4C-1B4C 1C80-1C8A 1C90-1CBA 1CBD-1CBF 1CF2-1CF3 1CFA-1CFA 2C2F-2C2F 2C5F-2C5F 312E-312F 31BB-31BF 4DB6-4DBF 9FD6-9FFF
A7AE-A7AF A7B8-A7CD A7D0-A7D1 A7D3-A7D3 A7D5-A7DC A7F2-A7F6 A8FE-A8FE AB66-AB69""".split()
case("chars", "chars", [["letter-or-digit"] + NEWER_LETTERS, ["white-space"], ["lower"], ["upper"]])

# ---- json: settings, layout, weather ----------------------------------------
JSON_ODD = ["", " ", "null", "{}", "[]", "[1]", "1", "\"x\"", "{", "}", "{,}", "{\"a\"}", "{\"a\":}", "{\"a\":1,}", "{\"a\":1}x",
            "{\"a\":1}  ", "\ufeff{}", "\ufeff", "{a:1}", "{'a':'b'}", "{\"a\":'it\\'s'}", "{\"a\":\"\\x\"}", "{\"a\":\"\\u00e9\\n\\/\"}",
            "{\"a\":\"\\u00\"}", "{\"a\":\"unterminated", "{\"a\":[1,2,]}", "{\"a\":[1 2]}", "{\"a\":[}", "{\"a\":tru}", "{\"a\":True}",
            "{\"a\":-}", "{:1}", "{\"a\":1 \"b\":2}", "{\"a\":{\"b\":{}}}", "{\"a\":\"\\ud83d\"}", "{\"a\":\"\\/Date(0)\\/\"}", "nope",
            "{\"__type\":\"x\",\"cardOpacity\":55}", "[" * 99 + "]" * 99, "[" * 101 + "]" * 101, "{\"a\":" + "[" * 100 + "]" * 100 + "}",
            "// c\n{}", "{\"a\":1,\"a\":2}", "{null:1}", "{\"a\":+1}", "{\"a\":\u0661}", "{ \u00a0 }"]
NUMS = ["0", "1", "40", "39", "100", "101", "55.5", "54.5", "80.49", "-5", "1e2", "6E1", "1e400", "-1e400", "NaN", "Infinity", "007", ".5",
        "5.", "99999999999", "99999999999999999999999", "99999999999999999999999999999999999", "4294967296", "\"60\"", "true", "null",
        "[60]", "{}", "60.0000000000000000000000000001", "1_0", "1.2.3", "--1", "1-1"]
settings = [[j] for j in JSON_ODD]
settings += [['{"cardOpacity":%s}' % v] for v in NUMS]
settings += [['{"units":%s,"clock":%s}' % (u, c)] for u in ['"c"', '"f"', '"auto"', '"C"', "1", "null"]
             for c in ['"12"', '"24"', "12", "24", '"auto"', "null"]]
settings += [['{"idlePhotos":%s,"clearTaskbar":%s,"launcher":%s}' % (v, v, v)] for v in ["true", "false", "null", "1", "\"true\"", "TRUE"]]
settings += [['{"photoFolder":%s}' % json.dumps(v)] for v in
             ["", "C:\\Users\\R&D\\Pics", "%USERPROFILE%\\x", "it's <b>", "\u0d28\u0d3f\u0d32\u0d02", "\U0001F600", "a\tb\nc\u0001\u007f\u0085\u2028\u2029", "\"q\""]]
settings += [['{"cards":%s}' % v] for v in ['{"Clock":false}', '{"Clock":0,"Media":false,"Nope":false}', "[]", "null", '{"clock":false}',
                                            '{"DayBanner":false,"Notes":true}']]
lats = ["11.2448", "0", "-90", "90", "90.0001", "-180", "75.7804", "1e1", "11.244799999999999", "0.1", "-0", "0.00001", "0.0001234",
        "123.45678901234567", "3.0000000000000004", "11.24479999999999961346", "-0.0", "1.10", "5e-324", "1e-7", "null", "\"11\""]
settings += [['{"weather":{"name":%s,"lat":%s,"lon":%s}}' % (nm, a, b)]
             for nm, a, b in [(R.choice(['"Kozhikode"', '""', '"  "', "null", "5", '"S\\u00e3o Paulo"']), a, R.choice(lats)) for a in lats for _ in range(4)]]
settings += [['{"weather":{"name":"X","lat":%s,"lon":%s}}' % (repr(round(R.uniform(-90, 90), R.randrange(0, 15))),
                                                             repr(round(R.uniform(-180, 180), R.randrange(0, 15))))] for _ in range(300)]
settings += [['{"weather":{"lat":1}}'], ['{"weather":[]}'], ['{"weather":{"lat":1,"lon":2}}']]
case("settings", "settings", settings)

layouts = [[j] for j in JSON_ODD if j.strip("\ufeff ") and not j.startswith("[[")]
layouts += [['{"Clock":{"Left":904,"Top":32},"_locked":true}'], ['{"_locked":1,"Clock":{"Left":1.5,"Top":-3e2}}'],
            ['{"Clock":{"Left":904}}'], ['{"Clock":null,"Media":{"Left":"1","Top":2}}'], ['{"_x":{"Left":1,"Top":2},"":{"Left":1,"Top":2}}'],
            ['{"B":{"Top":2,"Left":1},"A":{"Left":3,"Top":4},"B":{"Left":9,"Top":9}}'], ['{"A":{"Left":1e20,"Top":1e-9}}'],
            ['{"A":{"Left":0.1,"Top":123456789012345678}}'], ['{"A":{"Left":1e15,"Top":1e14}}'], ['{"A":{"Left":100000,"Top":0.0001}}'],
            ["{'Clock':{'Left':1,'Top':2}}"]]
LAYOUT = '{"Clock":{"Left":%s,"Top":%s},"Media":{"Left":%s,"Top":%s},"_locked":%s}'
# Positions are written on an 8px grid. A number that needs 17 digits can only
# come from a hand-edited file; .NET Framework sometimes prints its last digit
# one off, which reads back as the same number. So the text is compared up to 15
# digits, and what is read is compared exactly, whatever its length.
short = lambda: "%.15g" % (R.uniform(-1, 1) * 10 ** R.randrange(-8, 18))
case("layout-file", "layout-file", layouts
     + [[LAYOUT % (short(), short(), n(R.randrange(-500, 500) * 8), n(R.randrange(-500, 500) * 8), R.choice(["true", "false"]))]
        for _ in range(300)])
case("layout-read", "layout-read", layouts
     + [[LAYOUT % (repr(R.uniform(-4000, 4000)), repr(R.uniform(-3000, 3000)), short(), repr(R.random() * 10 ** R.randrange(-8, 18)), "true")]
        for _ in range(600)])


def forecast(temp, code, day, hi, lo):
    return ['{"latitude":11.25,"current_units":{"temperature_2m":"\u00b0C"},"current":{"time":"2026-12-22T12:00","interval":900,'
            '"temperature_2m":%s,"weather_code":%s,"is_day":%s},"daily":{"time":["2026-12-22"],"temperature_2m_max":%s,"temperature_2m_min":%s}}'
            % (temp, code, day, hi, lo)]


weather = [forecast("27.4", c, d, "[31.5]", "[22.5]") for c in list(range(0, 100)) + ["1.0", "2.6", "null", "-1"] for d in (0, 1)]
weather += [forecast(t, "3", "1", h, l) for t in ["0.5", "1.5", "2.5", "-0.5", "-1.5", "-2.5", "1e1", "null", '"5"', "1e400", "99999999999"]
            for h, l in [("[1.5]", "[0.5]"), ("[]", "[]"), ("null", "7"), ('["3"]', "[null]"), ("[-3.5, 9]", "[-4.5]")]]
weather += [forecast("5", "0", d, "[6]", "[4]") for d in ["null", "0.0", "0.4", "true", "\"0\"", "-1"]]
weather += [[j] for j in JSON_ODD] + [['{"current":{"temperature_2m":1,"weather_code":2}}'], ['{"daily":{}}'], ['{"error":true,"reason":"x"}']]
case("weather", "weather", weather)

geo = [['{"results":[{"id":1,"name":"Kozhikode","latitude":11.24802,"longitude":75.7804,"country":"India","admin1":"Kerala"}]}'],
       ['{"results":[{"name":"Singapore","latitude":1.28967,"longitude":103.85007,"country":"Singapore","admin1":"Singapore"},'
        '{"name":"","latitude":1,"longitude":2},{"name":"NoLat","longitude":2},{"name":"Bare","latitude":-1.5,"longitude":2},5,null,'
        '{"name":"Str","latitude":"1","longitude":2},{"name":"S\\u00e3o Paulo","latitude":-23.5475,"longitude":-46.63611,"country":"","admin1":null}]}'],
       ['{"generationtime_ms":0.4}'], ['{"results":[]}'], ['{"results":{}}'], ['{"results":null}']] + [[j] for j in JSON_ODD]
case("geo", "geo", geo)

# ---- app search -------------------------------------------------------------
APPS = ["Visual Studio Code", "Visual Studio 2022", "Visual Studio Installer", "Microsoft Edge", "Google Chrome", "Firefox", "Notepad",
        "Notepad++", "Steps Recorder", "Calculator", "Calendar", "Control Panel", "Command Prompt", "Windows PowerShell", "PowerShell 7 (x64)",
        "PowerShell 7 (x86)", "Terminal", "Uninstall Notepad++", "uninst helper", "7-Zip File Manager", "Paint", "Paint 3D", "Photos", "Spotify",
        "Slack", "Snipping Tool", "Task Manager", "Recovery Drive", "RecoveryDrive", "\u0d28\u0d3f\u0d32\u0d02", "\u00c9diteur", "\u0130stanbul Kart",
        "STRASSE", "Stra\u00dfe", "\u03a3\u0391\u03a3", "\U0001F600 Emoji Panel", "---", "", " ", "a", "A", "O\u2019Reilly", "Caf\u00e9 au lait",
        "Cafe\u0301", "x\u00b2 Solver", "\u2167 Eight", "\u4e2d\u6587 \u8f93\u5165\u6cd5", "Wi-Fi", "C++ Tools", ".NET", "Git GUI", "Git Bash", "Git CMD"]
QUERIES = ["vsc", "vs", "code", "visual", "visual studio code", "Visual  Studio", "std vis", "vscd", "note", "notepad", "notepad++", "un", "unin",
           "uninstall", "cal", "calc", "c", "", " ", "\t", "chrome goog", "power 7", "ps", "pt", "7", "7z", "zip", "paint 3", "recovery", "recoverydrive",
           "\u0d28\u0d3f", "\u00e9d", "\u00c9D", "ist", "\u0130", "strasse", "\u03c3\u03b1\u03c2", "\u03c3\u03b1\u03c3", "emoji", "\U0001F600", "-", "o'r",
           "caf\u00e9", "x2", "\u00b2", "\u4e2d", "wifi", "wi fi", "net", ".net", "git g", "g g", "gb", "tskmgr", "tmg", "a", "aa", "zzz", "\u00a0note\r\n"]
case("words", "words", [[a] for a in APPS])
case("score", "score", [[a, q] for a in APPS for q in QUERIES])
case("collapse", "collapse", [[q] for q in QUERIES + [None, " a \t b\u3000c\u2003d\u0085e\u200bf\u180eg ", "\u2028x\ufeffy"]])
ranks = []
# The app removes duplicates before ranking, so "a" and "A" never meet there.
LISTED = [a for a in APPS if a != "A"]
for q in QUERIES:
    ranks.append([q, "8"] + ["%s=0" % a for a in LISTED])
    for _ in range(4):
        some = R.sample(LISTED, 20)
        ranks.append([q, str(R.choice([1, 3, 8]))] + ["%s=%d" % (a, R.choice([0, 0, 0, 1, 5, 29, 30, 31, 900])) for a in some])
case("rank", "rank", ranks)
case("dedupe", "dedupe", [APPS, ["Recovery Drive", "RecoveryDrive", "recovery-drive", "RECOVERY DRIVE!"], ["---", "!!!", "-", " "]])
IDS = ["Microsoft.WindowsTerminal_8wekyb3d8bbwe!App", "Microsoft.WindowsTerminal_8WEKYB3D8BBWE!App", "x_8wekyb3d8bbwe!a/b", "x_8wekyb3d8bbwe!a!b",
       "x_8wekyb3d8bbw!a", "_8wekyb3d8bbwe!a", "a!b_8wekyb3d8bbwe!c", "x_8wekyb3d8bbwe!", "x_8wekyb3d8bbwe!a\n", "x_8wekyb3d8bbwe!a\\b", "", None, "Chrome",
       "a b_8wekyb3d8bbwe!A pp", "\u00e9_8wekyb3d8bbwe!\u00e9", "x_8we\u212ayb3d8bbwe!a", "x_8wekyb3d8bbwe_8wekyb3d8bbwe!a", "a/b_8wekyb3d8bbwe!c"]
case("packaged", "packaged", [[i] for i in IDS])
case("apps-folder", "apps-folder", [[t, a] for t in ["C:\\Windows\\explorer.exe", "\"C:\\WINDOWS\\EXPLORER.EXE\"", " explorer.exe ", "cmd.exe", "", None, "x/explorer.exe"]
                                    for a in ["shell:AppsFolder\\" + IDS[0], " \"SHELL:appsfolder\\X\" ", "shell:AppsFolder\\", "", None, "/e,C:\\",
                                              "shell:::{4234d49b-0245-4df3-b780-3893943456e1}\\Y", "\" shell:AppsFolder\\Z\""]])
case("known-folder", "known-folder", [["{%s}\\%s" % (g, f)] for g in
     ["1AC14E77-02E7-4E5D-B744-2EB1AE5198B7", "1ac14e77-02e7-4e5d-b744-2eb1ae5198b7", "D65231B0-B2F1-4857-A4CE-A8E7C6EA7D27",
      "F38BF404-1D43-42F2-9305-67DE0B28FC23", "6D809377-6AF0-444B-8957-A3773F02200E", "7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E",
      "00000000-0000-0000-0000-000000000000"] for f in ["magnify.exe", "a\\b.exe", ""]] + [["x"], ["{short}\\a"], [""]])

# ---- battery, weather age, units ---------------------------------------------
case("battery-status", "battery-status", [[p, m, c] for p in ("-1", "0", "1", "50", "99", "100") for m in "01" for c in "01"])
MINUTE = 600000000
AGES = sorted({m * MINUTE + d for m in (0, 1, 2, 5, 44, 45, 46, 59, 60, 89, 90, 91, 119, 120, 149, 150, 151, 210, 1439, 1440, 2849, 2850, 2879, 2880,
                                      2881, 3600, 5040, 6480, 14400, 525600) for d in (-1, 0, 1, MINUTE // 2 - 1, MINUTE // 2, MINUTE // 2 + 1)})
case("age", "age", [[str(a)] for a in AGES + [R.randrange(0, 20000 * MINUTE) for _ in range(300)] + [-5 * MINUTE]])
case("fahrenheit", "fahrenheit", [[c] for c in CULTURES if "-" in c])

# ---- taskbar ----------------------------------------------------------------
CLASSES = ["Notepad", "Progman", "progman", "WorkerW", "Shell_TrayWnd", "Windows.UI.Core.CoreWindow", "XamlExplorerHostIslandWindow",
           "NotifyIconOverflowWindow", "ApplicationFrameWindow", "", None]
case("counts-as-open", "counts-as-open",
     [[s, e, w, h, c] for s in ["94CF0000", "40000000", "0"] for e in ["0", "80", "40080", "8000000", "8040000", "8000080"]
      for w, h in [("800", "600"), ("1", "600"), ("2", "2"), ("800", "0")] for c in CLASSES])
case("shell-surface", "shell-surface", [[c, p] for c in CLASSES for p in
     ["StartMenuExperienceHost.exe", "searchhost.EXE", "SearchApp.exe", "explorer.exe", "", None]])

# ---- what the search starts ---------------------------------------------------
# At the end, so that the random inputs above stay what they were.
KEYS = ["shortcut:c:\\a.lnk", "SHORTCUT:C:\\A.LNK", "packaged:x_8wekyb3d8bbwe!app", "program:\u0d28\u0d3f.exe", "\u00e9", "\u00c9", "\u0131", "i",
        "stra\u00dfe", "STRASSE", "\u03c3", "\u03c2", "a'b<c>&d", ""]
counts = [[j] + more for j in [None] + JSON_ODD for more in ([], [KEYS[0]])]
counts += [['{"launches":{"a":%s}}' % v, "A"] for v in NUMS + ["0.99", "1.99", "999999.5", "1000000", "1000001"]]
counts += [['{"launches":%s}' % v] for v in ["null", "[]", "[1]", "5", '"x"', "{}"]] + [['{"Launches":{"a":3}}'], ['{"launches":{"a":1},"launches":{"b":2}}']]
counts += [["{\"launches\":{%s}}" % ",".join("%s:%d" % (json.dumps(k), R.randrange(0, 40)) for k in R.sample(KEYS, 6))]
           + [R.choice(KEYS) for _ in range(R.randrange(0, 6))] for _ in range(150)]
counts += [[None] + KEYS + KEYS[:3]]
case("launches", "launches", counts)
case("web-search", "web-search", [[q] for q in QUERIES + APPS + [None, " a \t b\u3000c", "c&a", "1+1=2?", "50% #x", "a/b\\c:d;e,f", "!'()*-._~",
     "\"<>[]{}|^`$@", "".join(chr(i) for i in range(32, 127)), "\u007f\u0080\u00ff\u0100\u07ff\u0800\uffff", "\U0001F600\U0010FFFF", "x" * 200]])

# ---- the settings window -------------------------------------------------------
SCALES = [0, 1, 3, 7, 64, 100, 200, 255, 1000, 65535, 4294967295]
case("brightness-percent", "brightness-percent", [[str(c), str(m)] for m in SCALES for c in sorted({0, 1, 2, 5, 25, 50, 99, m // 2, m // 3, m, 4294967295})])
case("brightness-level", "brightness-level", [[str(p), str(m)] for m in SCALES for p in [-2147483648, -4] + list(range(0, 101)) + [101, 250, 2147483647]])
STEPS = [None, "", "0,25,50,75,100", "100,75,50,25,0", "10,20,30,40,50,60,70,80,90,100", "50", "200,255", "0,1,2,3", "40,60", "60,40"]
case("brightness-nearest", "brightness-nearest", [[str(p), s] for s in STEPS for p in [-5, 300] + list(range(0, 101, 3)) + [5, 50, 55, 70, 100]])
MONITORS = ["DISPLAY\\LEN68F1\\4&3adeb2d7&0&UID4145_0", "\\\\?\\DISPLAY#LEN68F1#4&3adeb2d7&0&UID4145#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}",
            "\\\\.\\DISPLAY1", "", None, "display\\x_12", "DISPLAY\\_12", "DISPLAY\\x_", "DISPLAY\\x_1a", "DISPLAY\\x_1_2", "DISPLAY\\x_\u0663", "DISPLAY\\",
            "DISPLAY\\DISPLAY\\x_0", "DISPLAY#stra\u00dfe\u0131i#{a}#{b}_0", "DISPLAY\\a_0\\{x", "x DISPLAY#y"]
case("monitor-key", "monitor-key", [[m] for m in MONITORS])
case("monitor-name", "monitor-name", [[n] for n in [None, "", "LEN\0\0", "LEN T24i-30\0abc", " \u3000Dell \t", "\0", "\u0d28\u0d3f\U0001F600 "]])
case("display-number", "display-number", [[n] for n in [None, "", "\\\\.\\DISPLAY", "\\\\.\\DISPLAY2", "\\\\.\\DISPLAY12", "7", "007", "x\u0663", "x1\u0663", "x\u06631",
     "x2147483647", "x2147483648", "x99999999999999999999", "x1 ", "x-3"]])
case("palette", "palette", [[d, a] for d in "10" for a in [None, "4CC2FF", "000000", "FFFFFF", "0A64C8"]])

sys.stdout.reconfigure(newline="\n")
for c in cases:
    sys.stdout.write(json.dumps(c, ensure_ascii=True) + "\n")
