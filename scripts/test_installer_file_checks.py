"""Exercise the production Inno file checks with a temporary non-registering payload."""

import ctypes
import hashlib
import shutil
import subprocess
import tempfile
from contextlib import ExitStack, contextmanager
from ctypes import wintypes
from pathlib import Path


INSTALLER = Path(__file__).resolve().parents[1] / "tsf-tip" / "installer"


@contextmanager
def hold_read_only(path):
    """Allow hashing but deny replacement while setup checks the file."""
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    open_file = kernel.CreateFileW
    open_file.argtypes = [wintypes.LPCWSTR, wintypes.DWORD, wintypes.DWORD, ctypes.c_void_p,
                          wintypes.DWORD, wintypes.DWORD, wintypes.HANDLE]
    open_file.restype = wintypes.HANDLE
    handle = open_file(str(path), 0x80000000, 1, None, 3, 0, None)
    if handle == wintypes.HANDLE(-1).value:
        raise ctypes.WinError(ctypes.get_last_error())
    try:
        yield
    finally:
        kernel.CloseHandle(wintypes.HANDLE(handle))


def section(source, start, end):
    a = source.index(start)
    return source[a:source.index(end, a)]


def test_file_checks():
    common = (INSTALLER / "kaixin-common-code.iss").read_text("utf-8-sig")
    admin = (INSTALLER / "kaixin.iss").read_text("utf-8-sig")
    user = (INSTALLER / "kaixin-user.iss").read_text("utf-8-sig")
    rules = (INSTALLER / "kaixin-payload.iss").read_text("utf-8-sig")
    for source in (admin, user):
        assert '#include "kaixin-payload.iss"' in source
        assert "currentfilename" not in (source + common + rules).lower()
    ocr = section(admin, "function OcrIncluded", "function InitializeSetup")
    assert ocr == section(user, "function OcrIncluded", "function InitializeSetup")
    with tempfile.TemporaryDirectory() as root:
        work = Path(root)
        dest = work / "installed"
        files = ["srf_ime_setup.exe", "current_runtime_payload.txt", "component_manifest.ini",
                 "runtime/pkg/tip.dll", "skins/raycast-light/theme.json",
                 "RapidOCRLite/models/sample.onnx", "sample.txt"]
        rows = []
        for name in files:
            path = work / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(name.encode())
            rows.append(hashlib.sha256(path.read_bytes()).hexdigest() + " *" + name)
        (work / "package_manifest.sha256").write_text("\n".join(rows) + "\n", "utf-8")
        script = rf'''
#define KXPackageDir "{work}"
#define KXIncludeOcr "1"
#define KXComponentRapidOcrPayload ""
[Setup]
AppName=Kaixin file check test
AppVersion=1
DefaultDirName={dest}
PrivilegesRequired=lowest
UsePreviousAppDir=no
Uninstallable=no
CreateUninstallRegKey=no
CloseApplications=no
OutputDir={work}
OutputBaseFilename=check
[Files]
#include "{INSTALLER / "kaixin-payload.iss"}"
[Code]
var
  ComponentChecksReady, InstallRapidOcrPayloadComponent: Boolean;
  LockedIdenticalFiles: TStringList;
{section(common, "function InstalledComponentDiffers", "function QueryInstallDisplayVersion")}
{section(common, "function ShouldCopyFile", "function PrepareUpgradeFiles")}
{ocr}
function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := CheckOccupiedFiles(ExpandConstant('{{app}}'));
  if (Result = '') and FileExists(ExpandConstant('{{app}}\sample.txt')) and (LockedIdenticalFiles.Count <> 2) then
    Result := 'Expected two identical locked files';
end;
'''
        iss = work / "check.iss"
        iss.write_text(script, encoding="utf-8-sig")
        subprocess.run([shutil.which("ISCC.exe") or "ISCC.exe", "/Q", iss], check=True)
        for upgrading in (False, True):
            held = ["runtime/pkg/tip.dll", "RapidOCRLite/models/sample.onnx"]
            log = work / "setup.log"
            with ExitStack() as locks:
                if upgrading:
                    (dest / "sample.txt").write_bytes(b"old")
                    for name in held:
                        locks.enter_context(hold_read_only(dest / name))
                result = subprocess.run([work / "check.exe", "/VERYSILENT", "/SUPPRESSMSGBOXES",
                                         "/NORESTART", f"/LOG={log}"], timeout=45)
            assert result.returncode == 0, log.read_text("utf-8-sig", errors="replace")[-2000:]
            for name in files:
                target = name.replace("current_runtime_payload.txt", "staged_runtime_payload.txt")
                assert (dest / target).read_bytes() == name.encode(), name
            assert not (dest / "current_runtime_payload.txt").exists()
        # An occupied file with different bytes must stop the upgrade.
        conflict = dest / "runtime/pkg/tip.dll"
        conflict.write_bytes(b"older build")
        with hold_read_only(conflict):
            blocked = subprocess.run([work / "check.exe", "/VERYSILENT", "/SUPPRESSMSGBOXES",
                                      "/NORESTART", f"/LOG={log}"], timeout=45)
        assert blocked.returncode == 7, log.read_text("utf-8-sig", errors="replace")[-2000:]
        assert conflict.read_bytes() == b"older build"


if __name__ == "__main__":
    test_file_checks()
    print("Fresh and upgrade file checks passed")
