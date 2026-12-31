/* tripwire.exe: a harmless stand-in for ransomware, for the tripwire's VM
 * test (tests/vm/security-tripwire.ini, docs/security.md). It works only in
 * the folder it is given, and only if that folder holds the file
 * TRIPWIRE-TEST (which the test makes beside the files): each *.txt there
 * is rewritten (its text reversed) and renamed to *.txt.locked, one every
 * 50 ms, printing each. Nothing outside that folder is touched.
 *
 *   tripwire.exe FOLDER
 */
#include <windows.h>
#include <stdio.h>
#include <string.h>

int main(int argc, char **argv)
{
    char marker[MAX_PATH], pattern[MAX_PATH], path[MAX_PATH], locked[MAX_PATH];
    WIN32_FIND_DATAA fd;
    HANDLE h;
    int n = 0;
    if (argc != 2) {
        fprintf(stderr, "usage: tripwire.exe FOLDER\n");
        return 2;
    }
    snprintf(marker, sizeof marker, "%s\\TRIPWIRE-TEST", argv[1]);
    if (GetFileAttributesA(marker) == INVALID_FILE_ATTRIBUTES) {
        fprintf(stderr, "tripwire: %s has no TRIPWIRE-TEST file; nothing done\n", argv[1]);
        return 3;
    }
    snprintf(pattern, sizeof pattern, "%s\\*.txt", argv[1]);
    h = FindFirstFileA(pattern, &fd);
    if (h == INVALID_HANDLE_VALUE)
        return 4;
    do {
        FILE *f;
        char buf[4096];
        size_t len, i;
        snprintf(path, sizeof path, "%s\\%s", argv[1], fd.cFileName);
        f = fopen(path, "rb");
        if (!f)
            continue;
        len = fread(buf, 1, sizeof buf, f);
        fclose(f);
        for (i = 0; i < len / 2; i++) {
            char c = buf[i];
            buf[i] = buf[len - 1 - i];
            buf[len - 1 - i] = c;
        }
        f = fopen(path, "wb");
        if (!f)
            continue;
        fwrite(buf, 1, len, f);
        fclose(f);
        snprintf(locked, sizeof locked, "%s.locked", path);
        MoveFileA(path, locked);
        printf("TRIPWIRE-CHANGED %d %s\n", ++n, fd.cFileName);
        fflush(stdout);
        Sleep(50);
    } while (FindNextFileA(h, &fd));
    FindClose(h);
    printf("TRIPWIRE-DONE %d\n", n);
    return 0;
}
