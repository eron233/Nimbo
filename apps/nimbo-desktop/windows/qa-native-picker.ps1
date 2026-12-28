# Test-only fallback for an owned native dialog whose UIA descendant tree
# omits the file-name and affirmative controls. No user file listing is read.
if (-not ('NimboPickerQa.Native' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
namespace NimboPickerQa {
    public static class Native {
        private delegate bool ChildProc(IntPtr hwnd, IntPtr data);
        [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr hwnd, ChildProc callback, IntPtr data);
        [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
        [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
        [DllImport("user32.dll")] static extern bool IsWindowEnabled(IntPtr hwnd);
        [DllImport("user32.dll")] static extern bool IsChild(IntPtr parent, IntPtr window);
        [DllImport("user32.dll")] static extern IntPtr GetParent(IntPtr hwnd);
        [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
        [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr hwnd,uint command);
        [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr hwnd,StringBuilder b,int n);
        [StructLayout(LayoutKind.Sequential)] struct Rect { public int L,T,R,B; }
        [StructLayout(LayoutKind.Sequential)] struct Point { public int X,Y; }
        [StructLayout(LayoutKind.Sequential)] struct GuiInfo {
            public uint Size,Flags;
            public IntPtr Active,Focus,Capture,Menu,Move,Caret;
            public Rect CaretRect;
        }
        [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr hwnd,out Rect rect);
        [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(Point point);
        [DllImport("user32.dll")] static extern bool SetCursorPos(int x,int y);
        [DllImport("user32.dll")] static extern void mouse_event(uint flags,uint x,uint y,uint data,UIntPtr extra);
        [DllImport("user32.dll")] static extern bool GetGUIThreadInfo(uint thread,ref GuiInfo info);
        [DllImport("user32.dll")] static extern int GetDlgCtrlID(IntPtr hwnd);
        [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr hwnd, StringBuilder value, int capacity);
        [DllImport("user32.dll", CharSet=CharSet.Unicode, EntryPoint="SendMessageTimeoutW")]
        static extern IntPtr ReadText(IntPtr hwnd, uint message, UIntPtr wParam, StringBuilder buffer, uint flags, uint timeout, out UIntPtr result);
        static uint Pid(IntPtr h) { uint pid; GetWindowThreadProcessId(h,out pid); return pid; }
        static string ClassName(IntPtr h) { var b=new StringBuilder(128); GetClassName(h,b,b.Capacity); return b.ToString(); }
        static bool VisibleOwned(IntPtr h, IntPtr dialog, uint pid) {
            return h!=IntPtr.Zero && Pid(h)==pid && IsChild(dialog,h) && IsWindowVisible(h);
        }
        static bool Owned(IntPtr h, IntPtr dialog, uint pid) {
            return VisibleOwned(h,dialog,pid) && IsWindowEnabled(h);
        }
        static string Text(IntPtr h) {
            var b=new StringBuilder(1024);
            UIntPtr n;
            return ReadText(h,0x000D,(UIntPtr)b.Capacity,b,2,200,out n)!=IntPtr.Zero &&
                n.ToUInt64()<(ulong)b.Capacity ? b.ToString() : null;
        }
        static bool Filename(IntPtr h, IntPtr dialog, uint pid, bool save) {
            if (!Owned(h,dialog,pid) || ClassName(h)!="Edit") return false;
            if (GetDlgCtrlID(h)==1152 || GetDlgCtrlID(h)==1148) return true;
            // Only the native legacy File name container ID, not arbitrary
            // combo boxes (which could be file-type or search controls).
            for (IntPtr p=GetParent(h); p!=IntPtr.Zero && p!=dialog; p=GetParent(p)) {
                if (Pid(p)!=pid || !IsChild(dialog,p)) return false;
                // Save additionally permits a combo-backed Edit only with
                // the exact unique synthetic nonce, checked by Find.
                if ((GetDlgCtrlID(p)==1148 || save) && (ClassName(p)=="ComboBox" || ClassName(p)=="ComboBoxEx32")) return true;
            }
            return false;
        }
        // Inside the sandbox the browser window belongs to the contained process while the
        // broker, the given pid, shows the dialog. Zero means both are the same process.
        public static uint BrowserPid = 0;
        public static bool OwnedDialog(IntPtr dialog,IntPtr browser,uint pid,string title) {
            if (dialog==IntPtr.Zero || browser==IntPtr.Zero || dialog==browser || Pid(dialog)!=pid ||
                Pid(browser)!=(BrowserPid!=0 ? BrowserPid : pid) || GetWindow(dialog,4)!=browser || GetForegroundWindow()!=dialog ||
                ClassName(dialog)!="#32770" || !IsWindowVisible(dialog)) return false;
            var text=new StringBuilder(512);
            GetWindowText(dialog,text,text.Capacity);
            return text.ToString()==title;
        }
        public static string[] Inventory(IntPtr dialog,uint pid) { return Inventory(dialog,pid,null); }
        public static string[] Inventory(IntPtr dialog,uint pid,string suggestion) {
            if (Pid(dialog)!=pid || ClassName(dialog)!="#32770" || GetForegroundWindow()!=dialog) return Array.Empty<string>();
            var rows=new List<string>(); int inspected=0;
            EnumChildWindows(dialog,(h,data) => {
                if (++inspected>512) { rows.Add("control-limit"); return false; }
                if (Pid(h)!=pid || !IsChild(dialog,h)) return true;
                string cls=ClassName(h);
                string row=cls+" id="+GetDlgCtrlID(h)+" visible="+IsWindowVisible(h)+" enabled="+IsWindowEnabled(h);
                // Diagnose only the synthetic filename predicate and exact
                // affirmative caption. Never emit values, paths or listings.
                if (!String.IsNullOrEmpty(suggestion) && cls=="Edit" && Filename(h,dialog,pid,true)) {
                    string value=Text(h);
                    row+=" filename_candidate=true text_read_ok="+(value!=null)+
                        " nonce_full="+String.Equals(value,suggestion,StringComparison.Ordinal)+
                        " nonce_stem="+String.Equals(value,System.IO.Path.GetFileNameWithoutExtension(suggestion),StringComparison.Ordinal);
                } else if (!String.IsNullOrEmpty(suggestion) && cls=="Button" && GetDlgCtrlID(h)==1 && VisibleOwned(h,dialog,pid)) {
                    string value=Text(h); string caption=value?.Replace("&","").Trim();
                    row+=" text_read_ok="+(value!=null)+" caption_save="+(caption=="Save"||caption=="Salvar");
                }
                rows.Add(row);return true;
            },IntPtr.Zero);
            return rows.ToArray();
        }
        public static string VerifiedEditText(IntPtr dialog,IntPtr edit,uint pid) {
            return GetForegroundWindow()==dialog && Pid(dialog)==pid && Owned(edit,dialog,pid) &&
                ClassName(edit)=="Edit" ? Text(edit) : null;
        }
        public static bool FocusedEdit(IntPtr dialog,IntPtr edit,uint pid) {
            if (GetForegroundWindow()!=dialog || Pid(dialog)!=pid || !Owned(edit,dialog,pid) || ClassName(edit)!="Edit") return false;
            uint actual; uint thread=GetWindowThreadProcessId(dialog,out actual);
            var info=new GuiInfo { Size=(uint)Marshal.SizeOf<GuiInfo>() };
            return actual==pid && thread!=0 && GetGUIThreadInfo(thread,ref info) && info.Focus==edit;
        }
        static bool Hit(IntPtr h,int x,int y) {
            var hit=WindowFromPoint(new Point { X=x,Y=y });
            return hit==h || IsChild(h,hit);
        }
        public static bool ClickVerifiedChild(IntPtr dialog,IntPtr browser,uint pid,string title,IntPtr control) {
            Rect rect;
            if (!OwnedDialog(dialog,browser,pid,title) || !Owned(control,dialog,pid) ||
                !GetWindowRect(control,out rect) || rect.R<=rect.L || rect.B<=rect.T) return false;
            int x=rect.L+(rect.R-rect.L)/2, y=rect.T+(rect.B-rect.T)/2;
            if (!Hit(control,x,y) || !SetCursorPos(x,y) || !OwnedDialog(dialog,browser,pid,title) ||
                !Owned(control,dialog,pid) || !Hit(control,x,y)) return false;
            mouse_event(2,0,0,0,UIntPtr.Zero);
            mouse_event(4,0,0,0,UIntPtr.Zero);
            return true;
        }
        public static IntPtr[] Find(IntPtr dialog, uint pid, string action, string suggestion) {
            if (dialog==IntPtr.Zero || Pid(dialog)!=pid || ClassName(dialog)!="#32770" ||
                !IsWindowVisible(dialog) || GetForegroundWindow()!=dialog) return Array.Empty<IntPtr>();
            if (action=="Save" && String.IsNullOrEmpty(suggestion)) return Array.Empty<IntPtr>();
            var edits=new List<IntPtr>(); var buttons=new List<IntPtr>();
            int inspected=0; bool overflow=false;
            EnumChildWindows(dialog,(h,data) => {
                if (++inspected>512) { overflow=true; return false; }
                if (!VisibleOwned(h,dialog,pid)) return true;
                if (Filename(h,dialog,pid,action=="Save")) {
                    if (action=="Open" || String.Equals(Text(h),suggestion,StringComparison.Ordinal)) edits.Add(h);
                } else if (ClassName(h)=="Button" && GetDlgCtrlID(h)==1 && (action=="Open" || IsWindowEnabled(h))) {
                    string caption=Text(h)?.Replace("&","").Trim();
                    if ((action=="Open" && (caption=="Open" || caption=="Abrir")) ||
                        (action=="Save" && (caption=="Save" || caption=="Salvar"))) buttons.Add(h);
                }
                return true;
            },IntPtr.Zero);
            if (overflow || edits.Count!=1 || buttons.Count!=1 || GetForegroundWindow()!=dialog ||
                !Owned(edits[0],dialog,pid) || !VisibleOwned(buttons[0],dialog,pid) ||
                (action=="Save" && !IsWindowEnabled(buttons[0]))) return Array.Empty<IntPtr>();
            return new[] {edits[0],buttons[0]};
        }
    }
}
'@
}

function Find-QaNativePickerControls([IntPtr]$Dialog,[int]$PidValue,[ValidateSet('Open','Save')][string]$Action,[AllowNull()][string]$Suggestion=$null) {
    # Start with directly rooted UIA elements: we do not inject a dialog
    # result or bypass the normal file picker. Ambiguity remains a failure.
    $handles=[NimboPickerQa.Native]::Find($Dialog,$PidValue,$Action,$Suggestion)
    if ($handles.Count -ne 2) { return $null }
    try {
        $edit=[Windows.Automation.AutomationElement]::FromHandle($handles[0])
        $button=[Windows.Automation.AutomationElement]::FromHandle($handles[1])
        if ($edit.Current.ProcessId -ne $PidValue -or $button.Current.ProcessId -ne $PidValue -or
            $edit.Current.ControlType -ne [Windows.Automation.ControlType]::Edit -or
            $button.Current.ControlType -ne [Windows.Automation.ControlType]::Button -or
            -not $edit.Current.IsEnabled -or $edit.Current.IsOffscreen -or
            ($Action -eq 'Save' -and -not $button.Current.IsEnabled) -or $button.Current.IsOffscreen) { return $null }
        return [pscustomobject]@{edit=$edit;button=$button}
    } catch [Windows.Automation.ElementNotAvailableException] { return $null }
      catch [InvalidOperationException] { return $null }
}

# Actual keyboard/mouse fallback is permitted only for the uniquely identified
# native controls in the owned synthetic dialog and only before UIA input has
# been attempted. No direct result injection, blind input or retries.
function Set-QaNativePickerFixture(
    [IntPtr]$Dialog,[IntPtr]$Browser,[int]$PidValue,[string]$Title,
    [ValidateSet('Open','Save')][string]$Action,[string]$Path,
    [AllowNull()][string]$Suggestion,[string[]]$AllowedPrior,
    [scriptblock]$BeforeAction = {}
) {
    & $BeforeAction
    if ($Path -cnotmatch '^[A-Za-z]:\\[A-Za-z0-9 _.\\-]+$' -or $Path.Length -gt 260 -or
        -not [NimboPickerQa.Native]::OwnedDialog($Dialog,$Browser,$PidValue,$Title)) {
        throw 'Native picker path or ownership is not suitable for literal test input.'
    }
    $controls=@([NimboPickerQa.Native]::Find($Dialog,$PidValue,$Action,$Suggestion))
    if ($controls.Count -ne 2) { return $false }
    $edit=$controls[0]
    $prior=[NimboPickerQa.Native]::VerifiedEditText($Dialog,$edit,$PidValue)
    if ($null -eq $prior -or $prior -cnotin $AllowedPrior) {
        throw 'Native filename does not match a permitted synthetic value.'
    }
    & $BeforeAction
    if (-not [NimboPickerQa.Native]::ClickVerifiedChild($Dialog,$Browser,$PidValue,$Title,$edit)) {
        throw 'Cannot safely focus the unique native filename control.'
    }
    $clock=[Diagnostics.Stopwatch]::StartNew()
    while (-not [NimboPickerQa.Native]::FocusedEdit($Dialog,$edit,$PidValue) -and $clock.Elapsed.TotalSeconds -lt 2) {
        & $BeforeAction
        if (-not [NimboPickerQa.Native]::OwnedDialog($Dialog,$Browser,$PidValue,$Title)) { throw 'Native picker lost focus.' }
        Start-Sleep -Milliseconds 100
    }
    & $BeforeAction
    if (-not [NimboPickerQa.Native]::OwnedDialog($Dialog,$Browser,$PidValue,$Title) -or
        -not [NimboPickerQa.Native]::FocusedEdit($Dialog,$edit,$PidValue)) { throw 'Native filename control was not focused.' }
    [Windows.Forms.SendKeys]::SendWait('^a')
    & $BeforeAction
    if (-not [NimboPickerQa.Native]::OwnedDialog($Dialog,$Browser,$PidValue,$Title) -or
        -not [NimboPickerQa.Native]::FocusedEdit($Dialog,$edit,$PidValue)) { throw 'Native filename focus changed.' }
    [Windows.Forms.SendKeys]::SendWait($Path)
    $clock.Restart()
    do {
        & $BeforeAction
        if (-not [NimboPickerQa.Native]::OwnedDialog($Dialog,$Browser,$PidValue,$Title)) { throw 'Native picker changed after typing.' }
        $actual=[NimboPickerQa.Native]::VerifiedEditText($Dialog,$edit,$PidValue)
        if ($actual -ceq $Path) { break }
        Start-Sleep -Milliseconds 100
    } while ($clock.Elapsed.TotalSeconds -lt 2)
    if ($actual -cne $Path) { throw 'Native filename readback differs from the verified synthetic path.' }
    & $BeforeAction
    $confirmed=@([NimboPickerQa.Native]::Find($Dialog,$PidValue,$Action,$Path))
    if ($confirmed.Count -ne 2 -or $confirmed[0] -ne $edit -or $confirmed[1] -ne $controls[1] -or
        [NimboPickerQa.Native]::VerifiedEditText($Dialog,$edit,$PidValue) -cne $Path -or
        -not [NimboPickerQa.Native]::ClickVerifiedChild($Dialog,$Browser,$PidValue,$Title,$confirmed[1])) {
        throw 'Exact enabled native confirmation control unavailable after path readback.'
    }
    return $true
}
