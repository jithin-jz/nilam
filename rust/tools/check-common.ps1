# What the check scripts share.
[Diagnostics.CodeAnalysis.SuppressMessageAttribute('PSUseDeclaredVarsMoreThanAssignments', '', Justification = 'For the scripts that include this one.')]
param()
Add-Type -TypeDefinition @'
using System; using System.Collections.Generic; using System.Runtime.InteropServices; using System.Text;
public static class B {
  public delegate bool P(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(P p, IntPtr l);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern bool IsIconic(IntPtr h);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassNameW(IntPtr h, StringBuilder s, int n);
  [StructLayout(LayoutKind.Sequential)] public struct R { public int L,T,Rt,B; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  [StructLayout(LayoutKind.Sequential)] public struct P2 { public int X,Y; }
  [DllImport("user32.dll")] public static extern bool ScreenToClient(IntPtr h, ref P2 p);
  [DllImport("user32.dll")] static extern bool GetCursorPos(out P2 p);
  public static string Mouse() { P2 p; GetCursorPos(out p); return p.X + "," + p.Y; }
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
  [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int cx, int cy, uint f);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern uint GetDpiForSystem();
  [DllImport("user32.dll")] static extern bool AttachThreadInput(uint a, uint b, bool on);
  [DllImport("kernel32.dll")] static extern uint GetCurrentThreadId();
  [DllImport("user32.dll")] static extern bool GetKeyboardState(byte[] s);
  [DllImport("user32.dll")] static extern bool SetKeyboardState(byte[] s);
  // Presses the button on one window as far as that window's own thread can tell,
  // moves the window meanwhile, and lets go. The real mouse is not involved.
  public static bool Drag(IntPtr h, int x, int y, bool move) {
    uint pid, tid = GetWindowThreadProcessId(h, out pid), me = GetCurrentThreadId();
    if (!AttachThreadInput(me, tid, true)) return false;
    var k = new byte[256];
    try { GetKeyboardState(k); k[1] = 0x80; SetKeyboardState(k); PostMessageW(h, 0x201, (IntPtr)1, (IntPtr)0x140014);
      System.Threading.Thread.Sleep(300); GetKeyboardState(k); bool held = (k[1] & 0x80) != 0;
      if (move) SetWindowPos(h, IntPtr.Zero, x, y, 0, 0, 0x4015); System.Threading.Thread.Sleep(150);
      return held; }
    finally { GetKeyboardState(k); k[1] = 0; SetKeyboardState(k); PostMessageW(h, 0x202, IntPtr.Zero, (IntPtr)0x140014); AttachThreadInput(me, tid, false); }
  }
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetWindowTextW(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetMenuStringW(IntPtr m, uint i, StringBuilder s, int n, uint f);
  [DllImport("user32.dll")] static extern uint GetMenuState(IntPtr m, uint i, uint f);
  [DllImport("user32.dll")] static extern int GetMenuItemCount(IntPtr m);
  [DllImport("user32.dll")] static extern IntPtr SendMessageTimeoutW(IntPtr h, uint m, IntPtr w, IntPtr l, uint f, uint ms, out IntPtr r);
  [StructLayout(LayoutKind.Sequential)] public struct Icon { public int Size; public IntPtr Window; public uint Id; public Guid Guid; }
  [DllImport("shell32.dll")] static extern int Shell_NotifyIconGetRect(ref Icon i, out R r);
  public static string Title(IntPtr h) { var s=new StringBuilder(256); GetWindowTextW(h,s,256); return s.ToString(); }
  static string Class(IntPtr h) { var s=new StringBuilder(99); GetClassNameW(h,s,99); return s.ToString(); }
  // A window of the app by its class and title, shown or not.
  public static IntPtr Find(uint pid, string cls, string title) { var r=IntPtr.Zero; EnumWindows((h,_)=>{ uint p; GetWindowThreadProcessId(h, out p); if (p!=pid || Class(h)!=cls || (title!=null && Title(h)!=title)) return true; r=h; return false; }, IntPtr.Zero); return r; }
  public static bool HasTrayIcon(IntPtr h) { var i=new Icon { Window=h, Id=1 }; i.Size=Marshal.SizeOf(i); R r; return Shell_NotifyIconGetRect(ref i, out r)==0; }
  // The entries of an open menu; * is checked, - is greyed out, | is a line.
  public static string Entries(IntPtr menu) { IntPtr m; SendMessageTimeoutW(menu, 0x1E1, IntPtr.Zero, IntPtr.Zero, 2, 1000, out m); var l=new List<string>();
    for (uint i=0; i<GetMenuItemCount(m); i++) { uint f=GetMenuState(m,i,0x400); var s=new StringBuilder(99); GetMenuStringW(m,i,s,99,0x400); l.Add((f&0x800)!=0 ? "|" : ((f&8)!=0?"*":"")+((f&3)!=0?"-":"")+s); } return string.Join(",", l); }
  // The app's visible windows, front to back, and how many ordinary windows lie behind each.
  public static List<IntPtr> Of(uint pid) { var l = new List<IntPtr>(); EnumWindows((h,_)=>{ uint p; GetWindowThreadProcessId(h, out p); if (p==pid && IsWindowVisible(h)) l.Add(h); return true; }, IntPtr.Zero); return l; }
  public static int Behind(IntPtr card) { bool seen=false; int n=0; EnumWindows((h,_)=>{ if (h==card) { seen=true; return true; } if (seen && IsWindowVisible(h) && !IsIconic(h)) { var s=new StringBuilder(99); GetClassNameW(h,s,99); var c=s.ToString(); if (c!="Progman" && c!="WorkerW" && !c.StartsWith("HwndWrapper[Nilam") && !c.StartsWith("Nilam")) n++; } return true; }, IntPtr.Zero); return n; }
}
'@
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
$Auto = [Windows.Automation.AutomationElement]; $Kinds = [Windows.Automation.ControlType]
# What a screen reader finds in a window: every element of a kind, or the first
# with that name.
function Elements($window, $kind) { $Auto::FromHandle($window).FindAll('Descendants', [Windows.Automation.PropertyCondition]::new($Auto::ControlTypeProperty, $kind)) }
function Element($window, $kind, $name) { Elements $window $kind | Where-Object { $_.Current.Name -eq $name } | Select-Object -First 1 }
function Pattern-Of($element, $pattern) { $element.GetCurrentPattern($pattern::Pattern) }
[void][B]::SetProcessDPIAware()
$scale = [B]::GetDpiForSystem() / 96
$fail = 0
function Px($dip) { [int][Math]::Round($dip * $scale) }
function Check($name, $ok, $detail) { if ($ok) { "ok    $name" } else { "FAIL  $name  $detail"; $script:fail++ } }
function Wait-For([scriptblock]$t, $ms = 4000) { $sw=[Diagnostics.Stopwatch]::StartNew(); while ($sw.ElapsedMilliseconds -lt $ms) { if (& $t) { return $true }; Start-Sleep -Milliseconds 50 }; return $false }
function Spot($h) { $r=[B+R]::new(); [void][B]::GetWindowRect($h,[ref]$r); "$($r.L),$($r.T)" }
# The names of a profile's events end in a hash of its folder.
function Suffix-Of($dir) { $h = [uint32]2166136261; foreach ($c in $dir.ToUpperInvariant().ToCharArray()) { $h = [uint32]((([uint64]($h -bxor [uint32]$c)) * 16777619) % 4294967296) }; '.{0:X8}' -f $h }
