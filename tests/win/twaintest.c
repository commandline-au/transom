/* twaintest: a small TWAIN program for Transom's VM tests (tests/vm/scan.ini),
 * standing in for a Windows scanning program. It goes through the TWAIN
 * data source manager (twaindsm.dll) as such programs do; in Wine, every
 * SANE scanner is a TWAIN source there (Wine's sane.ds).
 *
 *   twaintest list               SOURCE <name> | <maker> | <family> for each
 *   twaintest scan TEXT OUT.bmp  opens the first source whose name, maker or
 *                                family has TEXT, scans one page at 100 dpi
 *                                without the source's own dialogue (a native
 *                                transfer) and saves it: SCANNED <w>x<h>
 *                                <bits> bits, or SCAN-FAIL <why>
 */
#include <windows.h>
#include <stdio.h>
#include <string.h>
#include "twain-min.h"

static DSM_ENTRYPROC entry;
static TW_IDENTITY app;
static HWND window;

static TW_UINT16 dsm(pTW_IDENTITY dest, TW_UINT32 dg, TW_UINT16 dat, TW_UINT16 msg, TW_MEMREF data)
{
    return entry(&app, dest, dg, dat, msg, data);
}

static int open_dsm(void)
{
    HMODULE lib = LoadLibraryA("twaindsm.dll");
    if (!lib) {
        printf("SCAN-FAIL no twaindsm.dll (%lu)\n", GetLastError());
        return 0;
    }
    entry = (DSM_ENTRYPROC)GetProcAddress(lib, "DSM_Entry");
    window = CreateWindowA("STATIC", "twaintest", 0, 0, 0, 10, 10, NULL, NULL, NULL, NULL);
    app.Id = 0;
    app.Version.MajorNum = 1;
    app.Version.MinorNum = 0;
    app.Version.Language = TWLG_ENGLISH;
    app.Version.Country = TWCY_AUSTRALIA;
    strcpy(app.Version.Info, "1.0");
    app.ProtocolMajor = TWON_PROTOCOLMAJOR;
    app.ProtocolMinor = TWON_PROTOCOLMINOR;
    app.SupportedGroups = DG_CONTROL | DG_IMAGE | DF_APP2;
    strcpy(app.Manufacturer, "Transom");
    strcpy(app.ProductFamily, "Tests");
    strcpy(app.ProductName, "twaintest");
    if (!entry || dsm(NULL, DG_CONTROL, DAT_PARENT, MSG_OPENDSM, (TW_MEMREF)&window) != TWRC_SUCCESS) {
        printf("SCAN-FAIL the source manager didn't open\n");
        return 0;
    }
    return 1;
}

/* The first source with TEXT in its names (any, with NULL). */
static int find_source(const char *text, TW_IDENTITY *found)
{
    TW_IDENTITY id;
    int n = 0, got = 0;
    TW_UINT16 rc = dsm(NULL, DG_CONTROL, DAT_IDENTITY, MSG_GETFIRST, &id);
    while (rc == TWRC_SUCCESS) {
        n++;
        if (!text)
            printf("SOURCE %s | %s | %s\n", id.ProductName, id.Manufacturer, id.ProductFamily);
        if (!got && text && (strstr(id.ProductName, text) || strstr(id.Manufacturer, text) || strstr(id.ProductFamily, text))) {
            *found = id;
            got = 1;
        }
        rc = dsm(NULL, DG_CONTROL, DAT_IDENTITY, MSG_GETNEXT, &id);
    }
    if (!text)
        printf("SOURCES %d\n", n);
    return got;
}

static void set_fix32(TW_IDENTITY *src, TW_UINT16 cap, int value)
{
    TW_CAPABILITY c;
    TW_ONEVALUE *one;
    TW_FIX32 f;
    c.Cap = cap;
    c.ConType = TWON_ONEVALUE;
    c.hContainer = GlobalAlloc(GHND, sizeof(TW_ONEVALUE));
    one = (TW_ONEVALUE *)GlobalLock(c.hContainer);
    one->ItemType = TWTY_FIX32;
    f.Whole = (TW_INT16)value;
    f.Frac = 0;
    memcpy(&one->Item, &f, sizeof f);
    GlobalUnlock(c.hContainer);
    dsm(src, DG_CONTROL, DAT_CAPABILITY, MSG_SET, &c);
    GlobalFree(c.hContainer);
}

/* A packed DIB (as a native transfer hands it over) as a .bmp file. */
static int save_dib(HGLOBAL dib, const char *path)
{
    BITMAPINFOHEADER *bi = (BITMAPINFOHEADER *)GlobalLock(dib);
    DWORD colours, stride, image, head;
    BITMAPFILEHEADER fh;
    FILE *f;
    if (!bi)
        return 0;
    colours = bi->biClrUsed ? bi->biClrUsed : (bi->biBitCount <= 8 ? 1u << bi->biBitCount : 0);
    stride = ((bi->biWidth * bi->biBitCount + 31) / 32) * 4;
    image = bi->biSizeImage ? bi->biSizeImage : stride * (DWORD)abs(bi->biHeight);
    head = bi->biSize + colours * sizeof(RGBQUAD);
    memset(&fh, 0, sizeof fh);
    fh.bfType = 0x4d42;
    fh.bfOffBits = sizeof fh + head;
    fh.bfSize = fh.bfOffBits + image;
    f = fopen(path, "wb");
    if (!f) {
        GlobalUnlock(dib);
        return 0;
    }
    fwrite(&fh, sizeof fh, 1, f);
    fwrite(bi, 1, head + image, f);
    fclose(f);
    printf("SCANNED %ldx%ld %d bits\n", (long)bi->biWidth, (long)abs(bi->biHeight), bi->biBitCount);
    GlobalUnlock(dib);
    return 1;
}

static int scan(const char *text, const char *out)
{
    TW_IDENTITY src;
    TW_USERINTERFACE ui;
    TW_IMAGEINFO info;
    TW_PENDINGXFERS pending;
    TW_MEMREF dib = NULL;
    DWORD until;
    int ready = 0, ok = 0;
    if (!find_source(text, &src)) {
        printf("SCAN-FAIL no source with '%s'\n", text);
        return 0;
    }
    if (dsm(NULL, DG_CONTROL, DAT_IDENTITY, MSG_OPENDS, &src) != TWRC_SUCCESS) {
        printf("SCAN-FAIL %s didn't open\n", src.ProductName);
        return 0;
    }
    printf("OPENED %s\n", src.ProductName);
    set_fix32(&src, ICAP_XRESOLUTION, 100);
    set_fix32(&src, ICAP_YRESOLUTION, 100);
    memset(&ui, 0, sizeof ui);
    ui.ShowUI = FALSE;
    ui.hParent = window;
    if (dsm(&src, DG_CONTROL, DAT_USERINTERFACE, MSG_ENABLEDS, &ui) != TWRC_SUCCESS) {
        printf("SCAN-FAIL the source wasn't enabled\n");
        goto close;
    }
    /* The source says it is ready through the window's messages. */
    until = GetTickCount() + 120000;
    while (!ready && GetTickCount() < until) {
        MSG m;
        while (PeekMessageA(&m, NULL, 0, 0, PM_REMOVE)) {
            TW_EVENT ev;
            ev.pEvent = (TW_MEMREF)&m;
            ev.TWMessage = MSG_NULL;
            if (dsm(&src, DG_CONTROL, DAT_EVENT, MSG_PROCESSEVENT, &ev) == TWRC_DSEVENT) {
                if (ev.TWMessage == MSG_XFERREADY)
                    ready = 1;
            } else {
                TranslateMessage(&m);
                DispatchMessageA(&m);
            }
        }
        Sleep(20);
    }
    if (!ready) {
        printf("SCAN-FAIL the source never said it was ready\n");
        goto disable;
    }
    if (dsm(&src, DG_IMAGE, DAT_IMAGEINFO, MSG_GET, &info) == TWRC_SUCCESS)
        printf("IMAGEINFO %ldx%ld %d bits\n", (long)info.ImageWidth, (long)info.ImageLength, info.BitsPerPixel);
    if (dsm(&src, DG_IMAGE, DAT_IMAGENATIVEXFER, MSG_GET, &dib) != TWRC_XFERDONE || !dib) {
        printf("SCAN-FAIL the transfer failed\n");
    } else {
        ok = save_dib((HGLOBAL)dib, out);
        if (!ok)
            printf("SCAN-FAIL %s couldn't be written\n", out);
        GlobalFree((HGLOBAL)dib);
    }
    memset(&pending, 0, sizeof pending);
    dsm(&src, DG_CONTROL, DAT_PENDINGXFERS, MSG_ENDXFER, &pending);
    if (pending.Count)
        dsm(&src, DG_CONTROL, DAT_PENDINGXFERS, MSG_RESET, &pending);
disable:
    dsm(&src, DG_CONTROL, DAT_USERINTERFACE, MSG_DISABLEDS, &ui);
close:
    dsm(NULL, DG_CONTROL, DAT_IDENTITY, MSG_CLOSEDS, &src);
    return ok;
}

int main(int argc, char **argv)
{
    int ok;
    setvbuf(stdout, NULL, _IONBF, 0);
    if (!open_dsm())
        return 1;
    if (argc >= 2 && !strcmp(argv[1], "list")) {
        find_source(NULL, NULL);
        ok = 1;
    } else if (argc >= 4 && !strcmp(argv[1], "scan")) {
        ok = scan(argv[2], argv[3]);
    } else {
        printf("usage: twaintest list | scan TEXT OUT.bmp\n");
        ok = 0;
    }
    dsm(NULL, DG_CONTROL, DAT_PARENT, MSG_CLOSEDSM, (TW_MEMREF)&window);
    return ok ? 0 : 1;
}
