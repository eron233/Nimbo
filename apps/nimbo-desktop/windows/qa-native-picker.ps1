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
        static bool Filename(IntPtr h, IntPtr dialog, uint pid) {
            if (!Owned(h,dialog,pid) || ClassName(h)!="Edit") return false;
            if (GetDlgCtrlID(h)==1152 || GetDlgCtrlID(h)==1148) return true;
            // Only the native legacy File name container ID, not arbitrary
            // combo boxes (which could be file-type or search controls).
            for (IntPtr p=GetParent(h); p!=IntPtr.Zero && p!=dialog; p=GetParent(p)) {
                if (Pid(p)!=pid || !IsChild(dialog,p)) return false;
                if (GetDlgCtrlID(p)==1148 && (ClassName(p)=="ComboBox" || ClassName(p)=="ComboBoxEx32")) return true;
            }
            return false;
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
                if (Filename(h,dialog,pid)) {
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
}
