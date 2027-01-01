# Every script that starts dash, or a setup that starts it, asks this first. It ends the script
# unless the profile is certainly one of a test: given, in the folder for tests, and not the real one,
# also not by a link, "..", or a short name. `bench` has its own (`crates/bench/src/guard.rs`).
#
#   Assert-TestProfile 'C:\...\profile'          for a start with --profile
#   Assert-TestProfile -Local 'C:\...\Local'     for one that is told another LOCALAPPDATA instead
Add-Type @'
using System; using System.IO; using System.Runtime.InteropServices; using System.Text;
namespace Dash { public class Whole {
    [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)] static extern IntPtr CreateFileW(string path, uint access, uint share, IntPtr a, uint how, uint flags, IntPtr b);
    [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)] static extern uint GetFinalPathNameByHandleW(IntPtr file, StringBuilder path, uint size, uint flags);
    [DllImport("kernel32")] static extern bool CloseHandle(IntPtr it);
    [DllImport("shell32", CharSet = CharSet.Unicode)] static extern int SHGetKnownFolderPath(ref Guid id, uint flags, IntPtr user, out IntPtr path);
    // What Windows says, whatever the variables of this process are.
    public static string Local() {
        var id = new Guid("F1B32785-6FBA-4FCF-9D55-7B8E7F157091"); IntPtr path;
        if (SHGetKnownFolderPath(ref id, 0, IntPtr.Zero, out path) != 0) throw new Exception("Windows does not say where the real profile is");
        var text = Marshal.PtrToStringUni(path); Marshal.FreeCoTaskMem(path); return text;
    }
    static string Real(string path) {
        var file = CreateFileW(path, 0, 7, IntPtr.Zero, 3, 0x02000000, IntPtr.Zero);
        if (file == new IntPtr(-1)) {
            var error = Marshal.GetLastWin32Error();
            if (error == 2 || error == 3) return null;
            throw new Exception("a folder could not be checked");
        }
        var name = new StringBuilder(32768); var size = GetFinalPathNameByHandleW(file, name, 32768, 0); CloseHandle(file);
        if (size == 0 || size >= 32768) throw new Exception("a folder could not be checked");
        return name.ToString();
    }
    // Where this really is. The last parts may be missing.
    public static string Path(string path) {
        if (path.Length < 3 || path[1] != ':' || (path[2] != '\\' && path[2] != '/')) throw new Exception("not a whole path");
        var there = System.IO.Path.GetFullPath(path).TrimEnd('\\'); var missing = "";
        while (true) {
            if (there.Length < 3) there += "\\";
            var real = Real(there);
            if (real != null) return (real.TrimEnd('\\') + missing).ToLowerInvariant() + "\\";
            try { File.GetAttributes(there); throw new Exception("a link that leads nowhere"); }
            catch (FileNotFoundException) { } catch (DirectoryNotFoundException) { }
            var above = System.IO.Path.GetDirectoryName(there);
            if (above == null) throw new Exception("no such drive");
            missing = "\\" + System.IO.Path.GetFileName(there) + missing; there = above;
        }
    }
} }
'@

function Assert-TestProfile([string]$Folder, [string]$Local, [string]$Tests = [IO.Path]::GetTempPath(), [string[]]$Real) {
    $ErrorActionPreference = 'Stop'
    if ($Folder -and $Local) { throw 'dash is not started: a profile or a place for it, not both' }
    if ($Local) { $Folder = Join-Path $Local 'dash' }
    if (-not $Folder) { throw 'dash is not started: no profile was given, so it would be the real one' }
    if ($Folder.StartsWith('-')) { throw 'dash is not started: an option stands where the profile should be' }
    if (-not $Real) { $Real = @(foreach ($it in [Dash.Whole]::Local(), $env:LOCALAPPDATA) { if ($it) { "$it\dash"; "$it\Programs\dash" } }) }
    $whole = [Dash.Whole]::Path($Folder)
    foreach ($it in $Real) {
        $it = [Dash.Whole]::Path($it)
        if ($whole.StartsWith($it) -or $it.StartsWith($whole)) { throw 'dash is not started: this is the real dash, or a folder around it' }
    }
    $for = [Dash.Whole]::Path($Tests)
    if (-not $whole.StartsWith($for) -or $whole -eq $for) { throw 'dash is not started: the profile is not in the folder for tests' }
}
