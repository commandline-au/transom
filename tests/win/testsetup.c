/* testsetup: a small installer for Transom's VM tests (tests/vm/win-install.ini).
 * It copies wintest.exe (from its own folder) to C:\Program Files\Transom
 * Test and makes Start Menu shortcuts to it and to an uninstaller, as real
 * installers do (IShellLink through COM).
 */
#define COBJMACROS
#include <windows.h>
#include <shlobj.h>
#include <shobjidl.h>
#include <objidl.h>
#include <stdio.h>

static int shortcut(const wchar_t *lnk, const wchar_t *target, const wchar_t *dir)
{
    IShellLinkW *sl;
    IPersistFile *pf;
    if (FAILED(CoCreateInstance(&CLSID_ShellLink, NULL, CLSCTX_INPROC_SERVER, &IID_IShellLinkW, (void **)&sl)))
        return 0;
    IShellLinkW_SetPath(sl, target);
    IShellLinkW_SetWorkingDirectory(sl, dir);
    int ok = SUCCEEDED(IShellLinkW_QueryInterface(sl, &IID_IPersistFile, (void **)&pf)) && SUCCEEDED(IPersistFile_Save(pf, lnk, TRUE));
    if (pf)
        IPersistFile_Release(pf);
    IShellLinkW_Release(sl);
    return ok;
}

int main(void)
{
    wchar_t me[MAX_PATH], src[MAX_PATH], pf[MAX_PATH], dir[MAX_PATH], exe[MAX_PATH], menu[MAX_PATH], lnk[MAX_PATH];
    GetModuleFileNameW(NULL, me, MAX_PATH);
    wcscpy(src, me);
    *wcsrchr(src, L'\\') = 0;
    wcscat(src, L"\\wintest.exe");
    SHGetFolderPathW(NULL, CSIDL_PROGRAM_FILES, NULL, 0, pf);
    swprintf(dir, MAX_PATH, L"%ls\\Transom Test", pf);
    CreateDirectoryW(dir, NULL);
    swprintf(exe, MAX_PATH, L"%ls\\wintest.exe", dir);
    if (!CopyFileW(src, exe, FALSE)) {
        printf("SETUP-FAIL copy %lu\n", GetLastError());
        return 1;
    }
    CoInitialize(NULL);
    SHGetFolderPathW(NULL, CSIDL_COMMON_PROGRAMS, NULL, 0, menu);
    wcscat(menu, L"\\Transom Test");
    CreateDirectoryW(menu, NULL);
    swprintf(lnk, MAX_PATH, L"%ls\\Transom Test.lnk", menu);
    int ok = shortcut(lnk, exe, dir);
    swprintf(lnk, MAX_PATH, L"%ls\\Uninstall Transom Test.lnk", menu);
    ok = ok && shortcut(lnk, L"C:\\windows\\system32\\cmd.exe", dir);
    printf(ok ? "SETUP-OK\n" : "SETUP-FAIL shortcut\n");
    return ok ? 0 : 1;
}
