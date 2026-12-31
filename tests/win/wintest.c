/* wintest: a Windows program for Transom's VM tests (tests/vm/win-*.ini).
 *
 *   wintest hello             prints WINTEST-HELLO, the user and folder
 *   wintest write PATH TEXT   writes a file: WRITE-OK or WRITE-FAIL <error>
 *   wintest read PATH         READ-OK <first line> or READ-FAIL <error>
 *   wintest net HOST PORT     NET-OK or NET-FAIL <error> (a TCP connection)
 *   wintest window RRGGBB     a window filled with one colour, for 20 s
 *   wintest d3d11 RRGGBB      Direct3D 11 clears a window to the colour;
 *                             prints the adapter (DXVK names the Vulkan GPU)
 *                             and the cleared back buffer's first pixel
 *   wintest mf FILE RRGGBB    Media Foundation's source reader (as games play
 *                             video): the first frame's middle is about the
 *                             colour, and the sound decodes: MF-OK
 *   wintest dshow FILE        DirectShow plays the file to its end: DSHOW-OK
 *   wintest script            the VBScript and JScript engines load (as MSI
 *                             installers use them): ENGINES-OK; and what
 *                             opening a .vbs file runs: VBS-OPENS <command>
 *   wintest text HEX...       draws each character (Unicode code points in
 *                             hex) in Segoe UI as forms do; TEXT-OK if each
 *                             has a glyph from some font, not the box drawn
 *                             for a character no font has
 *   wintest unix PATH ARGS    starts a Linux program (PATH as Windows sees it,
 *                             e.g. \\?\unix\usr\bin\sh), as the WebView2
 *                             runtime starts its engine; prints its output
 *                             and UNIX-EXIT <code>, or UNIX-FAIL <error>
 *   wintest link URL          opens a web address as a program's link does
 *                             (ShellExecute): LINK-OK, or LINK-FAIL <code>
 *   wintest flash RRGGBB SECS a window (with a title bar) that, SECS seconds
 *                             after it opens, asks for attention as programs
 *                             do (FlashWindowEx): FLASH-WINDOW, then
 *                             FLASH-SENT; it closes 30 s later
 *   wintest tone              plays a second of a 440 Hz tone through the
 *                             default sound device (winmm's waveOut, which
 *                             Wine sends to the sound server): TONE-OK
 *   wintest record            records half a second from the default
 *                             microphone (waveIn): RECORD-OK <bytes>
 *   wintest assoc             registers the .wtx file type as programs do
 *                             (HKCU\Software\Classes): its "open" verb writes
 *                             the file's path to Documents\opened.txt, its
 *                             "edit" ("Edit with Wintest") to edited.txt:
 *                             ASSOC-OK
 *   wintest theme             the Windows theme as programs that follow it
 *                             read it (HKCU): THEME-LIGHT apps system,
 *                             THEME-DWM AccentColor ColorizationColor
 *                             ColorizationAfterglow (hex), THEME-MENU
 *                             AccentColorMenu StartColorMenu, THEME-PALETTE
 *                             the 32 bytes of AccentPalette; THEME-OK if all
 *                             were there, else THEME-MISSING <value>
 */
#define COBJMACROS
#include <winsock2.h>
#include <ws2tcpip.h>
#include <windows.h>
#include <windowsx.h>
#include <d3d11.h>
#include <dxgi.h>
#include <mfapi.h>
#include <mfidl.h>
#include <mfreadwrite.h>
#include <dshow.h>
#include <activscp.h>
#include <shlwapi.h>
#include <shellapi.h>
#include <mmsystem.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static void out(const char *fmt, ...)
{
    va_list a;
    va_start(a, fmt);
    vprintf(fmt, a);
    va_end(a);
    printf("\n");
    fflush(stdout);
}

static COLORREF colour(const char *hex)
{
    unsigned long v = strtoul(hex, NULL, 16);
    return RGB((v >> 16) & 255, (v >> 8) & 255, v & 255);
}

static COLORREF fill;

static LRESULT CALLBACK paint_proc(HWND w, UINT m, WPARAM wp, LPARAM lp)
{
    if (m == WM_PAINT) {
        PAINTSTRUCT ps;
        HDC dc = BeginPaint(w, &ps);
        HBRUSH b = CreateSolidBrush(fill);
        RECT r;
        GetClientRect(w, &r);
        FillRect(dc, &r, b);
        DeleteObject(b);
        EndPaint(w, &ps);
        return 0;
    }
    if (m == WM_DESTROY) {
        PostQuitMessage(0);
        return 0;
    }
    return DefWindowProcA(w, m, wp, lp);
}

/* A borderless pop-up by default; "d3d11 RRGGBB keys" makes a normal window
 * (Wine maps a small borderless pop-up without the window manager, so it
 * never gets the keyboard; games' windows are normal or full-screen). */
static DWORD window_style = WS_POPUP | WS_VISIBLE;

static HWND make_window(WNDPROC proc)
{
    WNDCLASSA c = {0};
    c.lpfnWndProc = proc;
    c.hInstance = GetModuleHandleA(NULL);
    c.lpszClassName = "wintest";
    c.hCursor = LoadCursor(NULL, IDC_ARROW);
    RegisterClassA(&c);
    /* Large and placed at the top left, so the test's pixel check finds it. */
    HWND w = CreateWindowA("wintest", "wintest", window_style, 0, 0, 640, 480, NULL, NULL, c.hInstance, NULL);
    SetTimer(w, 1, 20000, NULL);
    return w;
}

static void run_loop(void)
{
    MSG m;
    while (GetMessageA(&m, NULL, 0, 0) > 0) {
        if (m.message == WM_TIMER)
            break;
        TranslateMessage(&m);
        DispatchMessageA(&m);
    }
}

/* cursor (R14, tests/vm/win-cursor.ini; C&C Remastered's invisible
 * cursor): a green window whose cursor is the program's own 32-bit colour
 * one (CreateIconIndirect from an ARGB DIB, as games make theirs), solid
 * red, 32 pixels, its hot spot at the top left. "cursor hide" hides it
 * instead (ShowCursor(FALSE)), as games that draw their own do. */
static HCURSOR colour_cursor;

static LRESULT CALLBACK cursor_proc(HWND w, UINT m, WPARAM wp, LPARAM lp)
{
    if (m == WM_SETCURSOR && LOWORD(lp) == HTCLIENT) {
        SetCursor(colour_cursor);
        return TRUE;
    }
    /* Keys, for the keyboard half of the test (C&C Remastered's Esc). */
    if (m == WM_KEYDOWN) {
        out("CURSOR-KEY %02x", (unsigned)wp);
        return 0;
    }
    return paint_proc(w, m, wp, lp);
}

static int cursor_window(int hide)
{
    BITMAPV5HEADER bi = {0};
    bi.bV5Size = sizeof bi;
    bi.bV5Width = 32;
    bi.bV5Height = -32;
    bi.bV5Planes = 1;
    bi.bV5BitCount = 32;
    bi.bV5Compression = BI_BITFIELDS;
    bi.bV5RedMask = 0x00ff0000;
    bi.bV5GreenMask = 0x0000ff00;
    bi.bV5BlueMask = 0x000000ff;
    bi.bV5AlphaMask = 0xff000000;
    void *bits = NULL;
    HDC dc = GetDC(NULL);
    HBITMAP colour = CreateDIBSection(dc, (BITMAPINFO *)&bi, DIB_RGB_COLORS, &bits, NULL, 0);
    ReleaseDC(NULL, dc);
    if (!colour || !bits) {
        out("CURSOR-FAIL dib %lu", GetLastError());
        return 1;
    }
    for (int i = 0; i < 32 * 32; i++)
        ((DWORD *)bits)[i] = 0xffff0000;
    HBITMAP mask = CreateBitmap(32, 32, 1, 1, NULL);
    ICONINFO ii = {FALSE, 0, 0, mask, colour};
    colour_cursor = CreateIconIndirect(&ii);
    if (!colour_cursor) {
        out("CURSOR-FAIL icon %lu", GetLastError());
        return 1;
    }
    fill = RGB(0x20, 0xc0, 0x40);
    HWND w = make_window(cursor_proc);
    SetTimer(w, 1, 120000, NULL);
    if (hide)
        ShowCursor(FALSE);
    out("CURSOR-OK");
    MSG msg;
    while (GetMessageA(&msg, NULL, 0, 0) > 0) {
        if (msg.message == WM_TIMER)
            break;
        TranslateMessage(&msg);
        DispatchMessageA(&msg);
    }
    return 0;
}

/* game [clip] [helper] [minimize] (R14, tests/vm/win-game.ini and
 * win-game-away.ini; Anno 2070 and C&C Remastered on the Dell M4700): a
 * borderless window the size of the screen, so Wine makes it full screen
 * before showing it, with the red cursor of "cursor" and its keys reported
 * (CURSOR-KEY). "clip" confines the cursor to it (ClipCursor), as games do,
 * for which Wine maps its full-screen InputOnly "clip window" over it (to a
 * pixel inside its edges: Wine doesn't confine to the whole screen, which
 * holds the pointer anyway).
 * "helper" shows a small window that must never be activated
 * (WS_EX_NOACTIVATE, with a title bar, 160x20, as a Steam or Ubisoft
 * helper's over Anno) three seconds later.
 * Losing activation is reported (GAME-INACTIVE): Anno minimised itself
 * then. "minimize" does what Direct3D does for a full-screen game (wined3d,
 * DXVK; EVE Online on the M4700, R14): it minimises itself when it loses
 * activation; minimised and restored are reported (GAME-MINIMISED,
 * GAME-RESTORED), and, as games do, it confines the cursor again each time
 * it is activated (GAME-CLIPPED).
 * "iconic" shows it minimised from the start (SW_SHOWMINNOACTIVE: Wine
 * maps it asking the window manager for IconicState, as for C&C
 * Remastered's window on the M4700, R14); "restore" then restores it
 * itself three seconds later and says two seconds after that whether it
 * is in front (GAME-FOREGROUND or GAME-BACKGROUND). Activation is
 * reported (GAME-ACTIVE). */
static int game_clip, game_min, game_clipped, game_iconic;

static LRESULT CALLBACK game_proc(HWND w, UINT m, WPARAM wp, LPARAM lp)
{
    if (m == WM_ACTIVATE && LOWORD(wp) == WA_INACTIVE) {
        out("GAME-INACTIVE");
        if (game_min && !IsIconic(w))
            ShowWindow(w, SW_MINIMIZE);
        return 0;
    }
    if (m == WM_ACTIVATE && LOWORD(wp) != WA_INACTIVE)
        out("GAME-ACTIVE");
    if (m == WM_ACTIVATE && game_clipped) {
        RECT r;
        GetWindowRect(w, &r);
        InflateRect(&r, -1, -1);
        out(ClipCursor(&r) ? "GAME-CLIPPED" : "GAME-CLIP-FAIL %lu", GetLastError());
        return 0;
    }
    if (m == WM_SIZE) {
        if (wp == SIZE_MINIMIZED && !game_iconic) {
            game_iconic = 1;
            out("GAME-MINIMISED");
        } else if (wp != SIZE_MINIMIZED && game_iconic) {
            game_iconic = 0;
            out("GAME-RESTORED");
        }
    }
    if (m == WM_TIMER && wp == 2) {
        KillTimer(w, 2);
        WNDCLASSA c = {0};
        c.lpfnWndProc = paint_proc;
        c.hInstance = GetModuleHandleA(NULL);
        c.lpszClassName = "wintest-helper";
        RegisterClassA(&c);
        HWND h = CreateWindowExA(WS_EX_NOACTIVATE, "wintest-helper", "", WS_CAPTION | WS_SYSMENU,
                                 560, 390, 160, 20, NULL, NULL, c.hInstance, NULL);
        ShowWindow(h, SW_SHOWNOACTIVATE);
        out("GAME-HELPER");
        return 0;
    }
    if (m == WM_TIMER && wp == 3) {
        KillTimer(w, 3);
        RECT r;
        GetWindowRect(w, &r);
        InflateRect(&r, -1, -1);
        out(ClipCursor(&r) ? "GAME-CLIPPED" : "GAME-CLIP-FAIL %lu", GetLastError());
        game_clipped = 1;
        return 0;
    }
    if (m == WM_TIMER && wp == 4) {
        KillTimer(w, 4);
        ShowWindow(w, SW_RESTORE);
        SetTimer(w, 5, 2000, NULL);
        return 0;
    }
    if (m == WM_TIMER && wp == 5) {
        KillTimer(w, 5);
        out(GetForegroundWindow() == w ? "GAME-FOREGROUND" : "GAME-BACKGROUND");
        return 0;
    }
    if (m == WM_DESTROY) {
        PostQuitMessage(0);
        return 0;
    }
    return cursor_proc(w, m, wp, lp);
}

static int game(int argc, char **argv)
{
    int helper = 0, iconic = 0, restore = 0;
    for (int i = 2; i < argc; i++) {
        if (!strcmp(argv[i], "iconic"))
            iconic = 1;
        if (!strcmp(argv[i], "restore"))
            restore = 1;
        if (!strcmp(argv[i], "clip"))
            game_clip = 1;
        if (!strcmp(argv[i], "helper"))
            helper = 1;
        if (!strcmp(argv[i], "minimize"))
            game_min = 1;
    }
    BITMAPV5HEADER bi = {0};
    bi.bV5Size = sizeof bi;
    bi.bV5Width = 32;
    bi.bV5Height = -32;
    bi.bV5Planes = 1;
    bi.bV5BitCount = 32;
    bi.bV5Compression = BI_BITFIELDS;
    bi.bV5RedMask = 0x00ff0000;
    bi.bV5GreenMask = 0x0000ff00;
    bi.bV5BlueMask = 0x000000ff;
    bi.bV5AlphaMask = 0xff000000;
    void *bits = NULL;
    HDC dc = GetDC(NULL);
    HBITMAP colour = CreateDIBSection(dc, (BITMAPINFO *)&bi, DIB_RGB_COLORS, &bits, NULL, 0);
    ReleaseDC(NULL, dc);
    if (!colour || !bits)
        return 1;
    for (int i = 0; i < 32 * 32; i++)
        ((DWORD *)bits)[i] = 0xffff0000;
    HBITMAP mask = CreateBitmap(32, 32, 1, 1, NULL);
    ICONINFO ii = {FALSE, 0, 0, mask, colour};
    colour_cursor = CreateIconIndirect(&ii);
    fill = RGB(0x20, 0xc0, 0x40);
    WNDCLASSA c = {0};
    c.lpfnWndProc = game_proc;
    c.hInstance = GetModuleHandleA(NULL);
    c.lpszClassName = "wintest-game";
    RegisterClassA(&c);
    int sw = GetSystemMetrics(SM_CXSCREEN), sh = GetSystemMetrics(SM_CYSCREEN);
    HWND w = CreateWindowA("wintest-game", "wintest game", WS_POPUP | (iconic ? 0 : WS_VISIBLE), 0, 0, sw, sh, NULL, NULL, c.hInstance, NULL);
    if (iconic)
        ShowWindow(w, SW_SHOWMINNOACTIVE);
    if (iconic && restore)
        SetTimer(w, 4, 3000, NULL);
    SetTimer(w, 1, 180000, NULL);
    if (game_clip)
        SetTimer(w, 3, 1500, NULL);
    if (helper)
        SetTimer(w, 2, 3000, NULL);
    out("GAME-OK %dx%d", sw, sh);
    MSG msg;
    while (GetMessageA(&msg, NULL, 0, 0) > 0) {
        if (msg.message == WM_TIMER && msg.wParam == 1)
            break;
        TranslateMessage(&msg);
        DispatchMessageA(&msg);
    }
    return 0;
}

/* rawmouse (R14, tests/vm/win-rawmouse.ini): a window reading the mouse
 * as Star Trek Online does, through Raw Input (WM_INPUT), clipping the
 * cursor to itself at the first click. Each left click is reported twice:
 * by Raw Input with the cursor's position then and the raw movement
 * summed so far (RAW-CLICK), and by the window message with its position
 * (MSG-CLICK), so a test sees whether raw movement and clicks arrive and
 * where Windows programs think they land. */
static LONG raw_dx, raw_dy;
static int raw_clicks;
/* "rawmouse framed" (R14, ETS2's clicks landing below and right of the
 * pointer): a normal window with a title bar, as a windowed game's, which
 * says where its client area is on the screen (RAW-ORIGIN) and clips the
 * cursor to its client area at the first click, as games do. */
static int raw_framed;

static void raw_origin(HWND w)
{
    POINT o = {0, 0};
    ClientToScreen(w, &o);
    out("RAW-ORIGIN %ld,%ld", o.x, o.y);
}

static LRESULT CALLBACK raw_proc(HWND w, UINT m, WPARAM wp, LPARAM lp)
{
    if (m == WM_INPUT) {
        RAWINPUT ri;
        UINT size = sizeof(ri);
        if (GetRawInputData((HRAWINPUT)lp, RID_INPUT, &ri, &size, sizeof(RAWINPUTHEADER)) != (UINT)-1 && ri.header.dwType == RIM_TYPEMOUSE) {
            if (!(ri.data.mouse.usFlags & MOUSE_MOVE_ABSOLUTE)) {
                raw_dx += ri.data.mouse.lLastX;
                raw_dy += ri.data.mouse.lLastY;
            }
            if (ri.data.mouse.usButtonFlags & RI_MOUSE_LEFT_BUTTON_DOWN) {
                POINT p;
                GetCursorPos(&p);
                ScreenToClient(w, &p);
                out("RAW-CLICK %d at %ld,%ld moved %ld,%ld", ++raw_clicks, p.x, p.y, raw_dx, raw_dy);
                if (raw_clicks == 1) {
                    RECT r;
                    if (raw_framed) {
                        GetClientRect(w, &r);
                        MapWindowPoints(w, NULL, (POINT *)&r, 2);
                    } else {
                        GetWindowRect(w, &r);
                    }
                    ClipCursor(&r);
                }
                if (raw_framed)
                    raw_origin(w);
            }
        }
    }
    if (m == WM_LBUTTONDOWN)
        out("MSG-CLICK at %d,%d", GET_X_LPARAM(lp), GET_Y_LPARAM(lp));
    if (m == WM_TIMER) {
        PostQuitMessage(0);
        return 0;
    }
    return paint_proc(w, m, wp, lp);
}

static int rawmouse(int framed)
{
    fill = RGB(0x20, 0x60, 0xe0);
    raw_framed = framed;
    if (framed)
        window_style = WS_OVERLAPPEDWINDOW | WS_VISIBLE;
    HWND w = make_window(raw_proc);
    SetTimer(w, 1, 120000, NULL);
    RAWINPUTDEVICE d = {1, 2, 0, w};
    if (!RegisterRawInputDevices(&d, 1, sizeof(d))) {
        out("RAWMOUSE-FAIL register %lu", GetLastError());
        return 1;
    }
    out("RAWMOUSE-OK");
    if (framed)
        raw_origin(w);
    MSG msg;
    while (GetMessageA(&msg, NULL, 0, 0) > 0) {
        TranslateMessage(&msg);
        DispatchMessageA(&msg);
    }
    ClipCursor(NULL);
    out("RAWMOUSE-DONE clicks %d moved %ld,%ld", raw_clicks, raw_dx, raw_dy);
    return 0;
}

static int d3d11(const char *hex)
{
    HWND w = make_window(DefWindowProcA);
    DXGI_SWAP_CHAIN_DESC sd = {0};
    sd.BufferCount = 2;
    sd.BufferDesc.Width = 640;
    sd.BufferDesc.Height = 480;
    sd.BufferDesc.Format = DXGI_FORMAT_R8G8B8A8_UNORM;
    sd.BufferUsage = DXGI_USAGE_RENDER_TARGET_OUTPUT;
    sd.OutputWindow = w;
    sd.SampleDesc.Count = 1;
    sd.Windowed = TRUE;
    sd.SwapEffect = DXGI_SWAP_EFFECT_FLIP_DISCARD;
    IDXGISwapChain *sc;
    ID3D11Device *dev;
    ID3D11DeviceContext *ctx;
    HRESULT hr = D3D11CreateDeviceAndSwapChain(NULL, D3D_DRIVER_TYPE_HARDWARE, NULL, 0, NULL, 0, D3D11_SDK_VERSION, &sd, &sc, &dev, NULL, &ctx);
    if (FAILED(hr)) {
        out("D3D11-FAIL %08lx", hr);
        return 1;
    }
    IDXGIDevice *dxgi;
    IDXGIAdapter *ad;
    DXGI_ADAPTER_DESC desc;
    if (SUCCEEDED(ID3D11Device_QueryInterface(dev, &IID_IDXGIDevice, (void **)&dxgi)) && SUCCEEDED(IDXGIDevice_GetAdapter(dxgi, &ad)) && SUCCEEDED(IDXGIAdapter_GetDesc(ad, &desc)))
        out("D3D11-ADAPTER %ls", desc.Description);
    ID3D11Texture2D *back;
    ID3D11RenderTargetView *rtv;
    if (FAILED(hr = IDXGISwapChain_GetBuffer(sc, 0, &IID_ID3D11Texture2D, (void **)&back))) {
        out("D3D11-FAIL buffer %08lx", hr);
        return 1;
    }
    if (FAILED(hr = ID3D11Device_CreateRenderTargetView(dev, (ID3D11Resource *)back, NULL, &rtv))) {
        out("D3D11-FAIL view %08lx", hr);
        return 1;
    }
    COLORREF c = colour(hex);
    float rgba[4] = {GetRValue(c) / 255.0f, GetGValue(c) / 255.0f, GetBValue(c) / 255.0f, 1.0f};
    /* The cleared back buffer, read back: what is presented. */
    ID3D11DeviceContext_OMSetRenderTargets(ctx, 1, &rtv, NULL);
    ID3D11DeviceContext_ClearRenderTargetView(ctx, rtv, rgba);
    D3D11_TEXTURE2D_DESC td;
    ID3D11Texture2D_GetDesc(back, &td);
    td.Usage = D3D11_USAGE_STAGING;
    td.BindFlags = 0;
    td.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
    td.MiscFlags = 0;
    ID3D11Texture2D *staging;
    D3D11_MAPPED_SUBRESOURCE map;
    if (SUCCEEDED(ID3D11Device_CreateTexture2D(dev, &td, NULL, &staging))) {
        ID3D11DeviceContext_CopyResource(ctx, (ID3D11Resource *)staging, (ID3D11Resource *)back);
        if (SUCCEEDED(ID3D11DeviceContext_Map(ctx, (ID3D11Resource *)staging, 0, D3D11_MAP_READ, 0, &map))) {
            const unsigned char *p = map.pData;
            out("D3D11-PIXEL %02x%02x%02x", p[0], p[1], p[2]);
            ID3D11DeviceContext_Unmap(ctx, (ID3D11Resource *)staging, 0);
        }
        ID3D11Texture2D_Release(staging);
    }
    out("D3D11-OK");
    DWORD until = GetTickCount() + 20000;
    while (GetTickCount() < until) {
        MSG m;
        while (PeekMessageA(&m, NULL, 0, 0, PM_REMOVE)) {
            /* keys that reach the game window (a click inside it mustn't
             * take them away: Starsworn, 2026-11-26) */
            if (m.message == WM_KEYDOWN)
                out("D3D11-KEY %u", (unsigned)m.wParam);
            DispatchMessageA(&m);
        }
        ID3D11DeviceContext_OMSetRenderTargets(ctx, 1, &rtv, NULL);
        ID3D11DeviceContext_ClearRenderTargetView(ctx, rtv, rgba);
        IDXGISwapChain_Present(sc, 1, 0);
        Sleep(16);
    }
    return 0;
}

static void widen(const char *s, WCHAR *w)
{
    MultiByteToWideChar(CP_ACP, 0, s, -1, w, MAX_PATH);
}

/* Draws one character (a code point) black on white, 48 pixels square,
 * with DrawTextW as Windows Forms does; returns the pixels (freed by the
 * caller) and the text's width. */
static DWORD *draw_char(HDC dc, HFONT font, unsigned cp, int *width)
{
    BITMAPINFO bi = {{sizeof(BITMAPINFOHEADER), 48, -48, 1, 32, BI_RGB}};
    WCHAR w[3] = {0};
    RECT r = {0, 0, 48, 48};
    SIZE sz;
    void *bits;
    int n = 1;
    if (cp >= 0x10000) {
        w[0] = 0xd800 + ((cp - 0x10000) >> 10);
        w[1] = 0xdc00 + ((cp - 0x10000) & 0x3ff);
        n = 2;
    } else
        w[0] = cp;
    HBITMAP bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &bits, NULL, 0);
    HGDIOBJ old = SelectObject(dc, bmp);
    SelectObject(dc, font);
    FillRect(dc, &r, GetStockObject(WHITE_BRUSH));
    SetTextColor(dc, RGB(0, 0, 0));
    SetBkMode(dc, TRANSPARENT);
    DrawTextW(dc, w, n, &r, DT_SINGLELINE | DT_NOPREFIX);
    GetTextExtentPoint32W(dc, w, n, &sz);
    *width = sz.cx;
    GdiFlush();
    DWORD *copy = malloc(48 * 48 * 4);
    memcpy(copy, bits, 48 * 48 * 4);
    SelectObject(dc, old);
    DeleteObject(bmp);
    return copy;
}

/* Each character must draw something other than the box drawn for one no
 * font has (U+0378, unassigned), in the box's width: a character outside
 * the BMP drawn as two halves starts with that box. */
static int text(int n, char **cps)
{
    HDC dc = CreateCompatibleDC(NULL);
    HFONT font = CreateFontW(-32, 0, 0, 0, FW_NORMAL, 0, 0, 0, DEFAULT_CHARSET, 0, 0, ANTIALIASED_QUALITY, 0, L"Segoe UI");
    int bw, w, ok = 1;
    DWORD *box = draw_char(dc, font, 0x378, &bw);
    for (int i = 0; i < n; i++) {
        unsigned cp = strtoul(cps[i], NULL, 16);
        DWORD *px = draw_char(dc, font, cp, &w);
        int ink = 0, same = 1;
        for (int p = 0; p < 48 * 48; p++) {
            ink += (px[p] & 0xffffff) != 0xffffff;
            if (p % 48 < bw && px[p] != box[p])
                same = 0;
        }
        int good = ink && !same;
        out("TEXT U+%04X %s (width %d, ink %d)", cp, good ? "drawn" : "MISSING", w, ink);
        ok &= good;
        free(px);
    }
    out(ok ? "TEXT-OK" : "TEXT-FAIL");
    return !ok;
}

static int script(void)
{
    const WCHAR *names[] = {L"VBScript", L"JScript"};
    WCHAR cmd[MAX_PATH] = L"(nothing)";
    DWORD n = MAX_PATH;
    int ok = 1;
    CoInitialize(NULL);
    for (int i = 0; i < 2; i++) {
        CLSID clsid;
        IActiveScript *engine = NULL;
        HRESULT hr = CLSIDFromProgID(names[i], &clsid);
        if (SUCCEEDED(hr))
            hr = CoCreateInstance(&clsid, NULL, CLSCTX_INPROC_SERVER, &IID_IActiveScript, (void **)&engine);
        if (FAILED(hr)) {
            out("ENGINE-FAIL %ls 0x%08lx", names[i], hr);
            ok = 0;
        } else
            IActiveScript_Release(engine);
    }
    if (ok)
        out("ENGINES-OK");
    AssocQueryStringW(0, ASSOCSTR_COMMAND, L".vbs", NULL, cmd, &n);
    out("VBS-OPENS %ls", cmd);
    return !ok;
}

/* The next sample a source reader gives for a stream, skipping gaps. */
static IMFSample *next_sample(IMFSourceReader *r, DWORD stream, HRESULT *hr)
{
    IMFSample *s = NULL;
    for (int i = 0; i < 100 && !s; i++) {
        DWORD index, flags = 0;
        LONGLONG ts;
        if (FAILED(*hr = IMFSourceReader_ReadSample(r, stream, 0, &index, &flags, &ts, &s)) || (flags & MF_SOURCE_READERF_ENDOFSTREAM))
            break;
    }
    return s;
}

static int mf(const char *path, const char *hex)
{
    WCHAR w[MAX_PATH];
    widen(path, w);
    CoInitializeEx(NULL, COINIT_MULTITHREADED);
    HRESULT hr = MFStartup(MF_VERSION, 0);
    if (FAILED(hr)) {
        out("MF-FAIL startup %08lx", hr);
        return 1;
    }
    IMFAttributes *attr;
    MFCreateAttributes(&attr, 1);
    IMFAttributes_SetUINT32(attr, &MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, TRUE);
    IMFSourceReader *r;
    if (FAILED(hr = MFCreateSourceReaderFromURL(w, attr, &r))) {
        out("MF-FAIL open %08lx", hr);
        return 1;
    }
    IMFMediaType *t;
    MFCreateMediaType(&t);
    IMFMediaType_SetGUID(t, &MF_MT_MAJOR_TYPE, &MFMediaType_Video);
    IMFMediaType_SetGUID(t, &MF_MT_SUBTYPE, &MFVideoFormat_RGB32);
    if (FAILED(hr = IMFSourceReader_SetCurrentMediaType(r, MF_SOURCE_READER_FIRST_VIDEO_STREAM, NULL, t))) {
        out("MF-FAIL video type %08lx", hr);
        return 1;
    }
    IMFMediaType_Release(t);
    IMFSample *s = next_sample(r, MF_SOURCE_READER_FIRST_VIDEO_STREAM, &hr);
    if (!s) {
        out("MF-FAIL video %08lx", hr);
        return 1;
    }
    IMFMediaType *cur;
    UINT64 size = 0;
    IMFSourceReader_GetCurrentMediaType(r, MF_SOURCE_READER_FIRST_VIDEO_STREAM, &cur);
    IMFMediaType_GetUINT64(cur, &MF_MT_FRAME_SIZE, &size);
    UINT32 width = size >> 32, height = (UINT32)size;
    IMFMediaBuffer *b;
    BYTE *p;
    DWORD len;
    IMFSample_ConvertToContiguousBuffer(s, &b);
    IMFMediaBuffer_Lock(b, &p, NULL, &len);
    /* RGB32: blue, green, red, unused; the middle pixel. */
    DWORD at = ((height / 2) * width + width / 2) * 4;
    if (!width || at + 3 >= len) {
        out("MF-FAIL frame %ux%u, %lu bytes", width, height, len);
        return 1;
    }
    COLORREF want = colour(hex);
    out("MF-VIDEO %ux%u %02x%02x%02x", width, height, p[at + 2], p[at + 1], p[at]);
    int off = abs(p[at + 2] - GetRValue(want)) + abs(p[at + 1] - GetGValue(want)) + abs(p[at] - GetBValue(want));
    IMFMediaBuffer_Unlock(b);
    if (off > 30) {
        out("MF-FAIL colour");
        return 1;
    }
    MFCreateMediaType(&t);
    IMFMediaType_SetGUID(t, &MF_MT_MAJOR_TYPE, &MFMediaType_Audio);
    IMFMediaType_SetGUID(t, &MF_MT_SUBTYPE, &MFAudioFormat_PCM);
    if (FAILED(hr = IMFSourceReader_SetCurrentMediaType(r, MF_SOURCE_READER_FIRST_AUDIO_STREAM, NULL, t))) {
        out("MF-FAIL audio type %08lx", hr);
        return 1;
    }
    if (!next_sample(r, MF_SOURCE_READER_FIRST_AUDIO_STREAM, &hr)) {
        out("MF-FAIL audio %08lx", hr);
        return 1;
    }
    out("MF-OK");
    return 0;
}

static int dshow(const char *path)
{
    WCHAR w[MAX_PATH];
    widen(path, w);
    CoInitialize(NULL);
    IGraphBuilder *g;
    IMediaControl *c;
    IMediaEvent *e;
    HRESULT hr = CoCreateInstance(&CLSID_FilterGraph, NULL, CLSCTX_INPROC_SERVER, &IID_IGraphBuilder, (void **)&g);
    if (FAILED(hr)) {
        out("DSHOW-FAIL graph %08lx", hr);
        return 1;
    }
    if (FAILED(hr = IGraphBuilder_RenderFile(g, w, NULL))) {
        out("DSHOW-FAIL render %08lx", hr);
        return 1;
    }
    IGraphBuilder_QueryInterface(g, &IID_IMediaControl, (void **)&c);
    IGraphBuilder_QueryInterface(g, &IID_IMediaEvent, (void **)&e);
    IMediaControl_Run(c);
    long code = 0;
    hr = IMediaEvent_WaitForCompletion(e, 20000, &code);
    if (FAILED(hr) || code != EC_COMPLETE) {
        out("DSHOW-FAIL play %08lx %ld", hr, code);
        return 1;
    }
    out("DSHOW-OK");
    return 0;
}

/* A window that asks for attention after a while (FlashWindowEx). */
static int flash(const char *hex, int secs)
{
    fill = colour(hex);
    window_style = WS_OVERLAPPEDWINDOW | WS_VISIBLE;
    HWND w = make_window(paint_proc);
    SetTimer(w, 1, (secs + 30) * 1000, NULL);
    SetTimer(w, 2, secs * 1000, NULL);
    out("FLASH-WINDOW");
    MSG m;
    while (GetMessageA(&m, NULL, 0, 0) > 0) {
        if (m.message == WM_TIMER && m.wParam == 2) {
            KillTimer(w, 2);
            FLASHWINFO f = {sizeof f, w, FLASHW_ALL | FLASHW_TIMERNOFG, 0, 0};
            FlashWindowEx(&f);
            out("FLASH-SENT");
            continue;
        }
        if (m.message == WM_TIMER)
            break;
        TranslateMessage(&m);
        DispatchMessageA(&m);
    }
    return 0;
}

/* Sound out and in through winmm (Wine: winepulse, the sound server). */
static int wave_out(void)
{
    WAVEFORMATEX f = {WAVE_FORMAT_PCM, 2, 44100, 44100 * 4, 4, 16, 0};
    static short pcm[44100 * 2];
    for (int i = 0; i < 44100; i++)
        pcm[2 * i] = pcm[2 * i + 1] = (short)(12000 * sin(2 * 3.14159265 * 440 * i / 44100.0));
    HWAVEOUT h;
    MMRESULT r = waveOutOpen(&h, WAVE_MAPPER, &f, 0, 0, CALLBACK_NULL);
    if (r != MMSYSERR_NOERROR) {
        out("TONE-FAIL open %u", r);
        return 1;
    }
    WAVEHDR hdr = {(LPSTR)pcm, sizeof pcm};
    waveOutPrepareHeader(h, &hdr, sizeof hdr);
    if ((r = waveOutWrite(h, &hdr, sizeof hdr)) != MMSYSERR_NOERROR) {
        out("TONE-FAIL write %u", r);
        return 1;
    }
    for (int i = 0; i < 100 && !(hdr.dwFlags & WHDR_DONE); i++)
        Sleep(50);
    int done = (hdr.dwFlags & WHDR_DONE) != 0;
    waveOutReset(h);
    waveOutUnprepareHeader(h, &hdr, sizeof hdr);
    waveOutClose(h);
    if (!done) {
        out("TONE-FAIL not played");
        return 1;
    }
    out("TONE-OK");
    return 0;
}

static int wave_in(void)
{
    WAVEFORMATEX f = {WAVE_FORMAT_PCM, 1, 44100, 44100 * 2, 2, 16, 0};
    static short pcm[22050];
    HWAVEIN h;
    MMRESULT r = waveInOpen(&h, WAVE_MAPPER, &f, 0, 0, CALLBACK_NULL);
    if (r != MMSYSERR_NOERROR) {
        out("RECORD-FAIL open %u", r);
        return 1;
    }
    WAVEHDR hdr = {(LPSTR)pcm, sizeof pcm};
    waveInPrepareHeader(h, &hdr, sizeof hdr);
    waveInAddBuffer(h, &hdr, sizeof hdr);
    waveInStart(h);
    for (int i = 0; i < 100 && !(hdr.dwFlags & WHDR_DONE); i++)
        Sleep(50);
    waveInReset(h);
    DWORD got = hdr.dwBytesRecorded;
    waveInUnprepareHeader(h, &hdr, sizeof hdr);
    waveInClose(h);
    if (!got) {
        out("RECORD-FAIL nothing recorded");
        return 1;
    }
    out("RECORD-OK %lu", got);
    return 0;
}

/* The theme values programs that follow Windows' theme read (HKCU). */
static int theme_dword(const char *key, const char *name, DWORD *v)
{
    DWORD n = sizeof *v;
    if (RegGetValueA(HKEY_CURRENT_USER, key, name, RRF_RT_REG_DWORD, NULL, v, &n) != ERROR_SUCCESS) {
        out("THEME-MISSING %s", name);
        return 0;
    }
    return 1;
}

/* What a Windows program sees of Transom's accessibility settings (R14,
 * docs/accessibility.md): Windows' high contrast flag, the window and text
 * colours, and the screen's DPI (the text size). */
static int show_access(void)
{
    HIGHCONTRASTA hc = { sizeof hc };
    BOOL got = SystemParametersInfoA(SPI_GETHIGHCONTRAST, sizeof hc, &hc, 0);
    out("ACCESS-HC %d", got ? (hc.dwFlags & HCF_HIGHCONTRASTON) ? 1 : 0 : -1);
    DWORD w = GetSysColor(COLOR_WINDOW), t = GetSysColor(COLOR_WINDOWTEXT);
    out("ACCESS-COLOURS %02x%02x%02x %02x%02x%02x", GetRValue(w), GetGValue(w), GetBValue(w), GetRValue(t), GetGValue(t), GetBValue(t));
    /* As a DPI-aware program: Windows (and Wine) give others 96. */
    SetProcessDPIAware();
    HDC dc = GetDC(NULL);
    out("ACCESS-DPI %d", GetDeviceCaps(dc, LOGPIXELSY));
    ReleaseDC(NULL, dc);
    out("ACCESS-OK");
    return 0;
}

static int show_theme(void)
{
    static const char *pers = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize";
    static const char *dwm = "Software\\Microsoft\\Windows\\DWM";
    static const char *accent = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Accent";
    DWORD apps = 9, sys = 9, ac = 0, cc = 0, ca = 0, menu = 0, start = 0;
    int ok = theme_dword(pers, "AppsUseLightTheme", &apps);
    ok &= theme_dword(pers, "SystemUsesLightTheme", &sys);
    ok &= theme_dword(dwm, "AccentColor", &ac);
    ok &= theme_dword(dwm, "ColorizationColor", &cc);
    ok &= theme_dword(dwm, "ColorizationAfterglow", &ca);
    ok &= theme_dword(accent, "AccentColorMenu", &menu);
    ok &= theme_dword(accent, "StartColorMenu", &start);
    out("THEME-LIGHT %lu %lu", apps, sys);
    out("THEME-DWM %08lx %08lx %08lx", ac, cc, ca);
    out("THEME-MENU %08lx %08lx", menu, start);
    BYTE pal[64];
    DWORD n = sizeof pal;
    if (RegGetValueA(HKEY_CURRENT_USER, accent, "AccentPalette", RRF_RT_REG_BINARY, NULL, pal, &n) != ERROR_SUCCESS || n != 32) {
        out("THEME-MISSING AccentPalette");
        ok = 0;
    } else {
        char hex[65];
        for (int i = 0; i < 32; i++)
            sprintf(hex + 2 * i, "%02x", pal[i]);
        out("THEME-PALETTE %s", hex);
    }
    if (ok)
        out("THEME-OK");
    return ok ? 0 : 1;
}

static int unix_program(int argc, char **argv)
{
    char cmd[4096] = "";
    for (int i = 0; i < argc; i++) {
        if (i)
            strcat(cmd, " ");
        strcat(cmd, "\"");
        strcat(cmd, argv[i]);
        strcat(cmd, "\"");
    }
    SECURITY_ATTRIBUTES sa = {sizeof sa, NULL, TRUE};
    HANDLE r, w;
    CreatePipe(&r, &w, &sa, 0);
    SetHandleInformation(r, HANDLE_FLAG_INHERIT, 0);
    STARTUPINFOA si = {sizeof si};
    si.dwFlags = STARTF_USESTDHANDLES;
    si.hStdOutput = w;
    si.hStdError = w;
    si.hStdInput = GetStdHandle(STD_INPUT_HANDLE);
    PROCESS_INFORMATION pi;
    if (!CreateProcessA(argv[0], cmd, NULL, NULL, TRUE, 0, NULL, NULL, &si, &pi)) {
        out("UNIX-FAIL %lu", GetLastError());
        return 1;
    }
    CloseHandle(w);
    char buf[512];
    DWORD n;
    while (ReadFile(r, buf, sizeof buf, &n, NULL) && n)
        fwrite(buf, 1, n, stdout);
    fflush(stdout);
    WaitForSingleObject(pi.hProcess, INFINITE);
    DWORD code = 0;
    GetExitCodeProcess(pi.hProcess, &code);
    out("UNIX-EXIT %lu", code);
    return 0;
}

static int open_link(const char *url)
{
    HINSTANCE r = ShellExecuteA(NULL, "open", url, NULL, NULL, SW_SHOWNORMAL);
    if ((INT_PTR)r <= 32) {
        out("LINK-FAIL %ld", (long)(INT_PTR)r);
        return 1;
    }
    out("LINK-OK");
    return 0;
}

int main(int argc, char **argv)
{
    if (argc >= 2 && !strcmp(argv[1], "hello")) {
        char user[256] = "", dir[MAX_PATH] = "";
        DWORD n = sizeof user;
        GetUserNameA(user, &n);
        GetCurrentDirectoryA(sizeof dir, dir);
        out("WINTEST-HELLO user=%s folder=%s", user, dir);
        return 0;
    }
    if (argc >= 2 && !strcmp(argv[1], "assoc")) {
        static const char *vals[][3] = {
            {"Software\\Classes\\.wtx", NULL, "Wintest.Doc"},
            {"Software\\Classes\\Wintest.Doc\\shell", NULL, "open"},
            {"Software\\Classes\\Wintest.Doc\\shell\\open", NULL, "&Open in Wintest"},
            {"Software\\Classes\\Wintest.Doc\\shell\\open\\command", NULL,
             "\"C:\\Programs\\Wintest\\wintest.exe\" write \"C:\\users\\User\\Documents\\opened.txt\" \"%1\""},
            {"Software\\Classes\\Wintest.Doc\\shell\\edit", NULL, "Edit with Wintest"},
            {"Software\\Classes\\Wintest.Doc\\shell\\edit\\command", NULL,
             "\"C:\\Programs\\Wintest\\wintest.exe\" write \"C:\\users\\User\\Documents\\edited.txt\" \"%1\""},
        };
        for (size_t i = 0; i < sizeof vals / sizeof vals[0]; i++) {
            HKEY k;
            if (RegCreateKeyExA(HKEY_CURRENT_USER, vals[i][0], 0, NULL, 0, KEY_WRITE, NULL, &k, NULL) ||
                RegSetValueExA(k, vals[i][1], 0, REG_SZ, (const BYTE *)vals[i][2], strlen(vals[i][2]) + 1)) {
                out("ASSOC-FAIL %s", vals[i][0]);
                return 1;
            }
            RegCloseKey(k);
        }
        out("ASSOC-OK");
        return 0;
    }
    if (argc >= 4 && !strcmp(argv[1], "write")) {
        HANDLE f = CreateFileA(argv[2], GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
        DWORD n;
        if (f == INVALID_HANDLE_VALUE || !WriteFile(f, argv[3], strlen(argv[3]), &n, NULL)) {
            out("WRITE-FAIL %lu", GetLastError());
            return 1;
        }
        CloseHandle(f);
        out("WRITE-OK");
        return 0;
    }
    if (argc >= 3 && !strcmp(argv[1], "read")) {
        char buf[256] = "";
        DWORD n = 0;
        HANDLE f = CreateFileA(argv[2], GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
        if (f == INVALID_HANDLE_VALUE || !ReadFile(f, buf, sizeof buf - 1, &n, NULL)) {
            out("READ-FAIL %lu", GetLastError());
            return 1;
        }
        buf[n] = 0;
        buf[strcspn(buf, "\r\n")] = 0;
        out("READ-OK %s", buf);
        return 0;
    }
    if (argc >= 4 && !strcmp(argv[1], "net")) {
        WSADATA d;
        struct addrinfo *ai, hints = {0};
        WSAStartup(MAKEWORD(2, 2), &d);
        hints.ai_socktype = SOCK_STREAM;
        int e = getaddrinfo(argv[2], argv[3], &hints, &ai);
        if (e) {
            out("NET-FAIL resolve %d", e);
            return 1;
        }
        SOCKET s = socket(ai->ai_family, SOCK_STREAM, 0);
        if (connect(s, ai->ai_addr, ai->ai_addrlen)) {
            out("NET-FAIL connect %d", WSAGetLastError());
            return 1;
        }
        out("NET-OK");
        return 0;
    }
    if (argc >= 2 && !strcmp(argv[1], "rawmouse"))
        return rawmouse(argc >= 3 && !strcmp(argv[2], "framed"));
    if (argc >= 3 && !strcmp(argv[1], "window")) {
        fill = colour(argv[2]);
        make_window(paint_proc);
        out("WINDOW-OK");
        run_loop();
        return 0;
    }
    if (argc >= 3 && !strcmp(argv[1], "d3d11")) {
        if (argc >= 4 && !strcmp(argv[3], "keys"))
            window_style = WS_OVERLAPPEDWINDOW | WS_VISIBLE;
        return d3d11(argv[2]);
    }
    if (argc >= 4 && !strcmp(argv[1], "mf"))
        return mf(argv[2], argv[3]);
    if (argc >= 3 && !strcmp(argv[1], "dshow"))
        return dshow(argv[2]);
    if (argc >= 2 && !strcmp(argv[1], "script"))
        return script();
    if (argc >= 3 && !strcmp(argv[1], "text"))
        return text(argc - 2, argv + 2);
    if (argc >= 3 && !strcmp(argv[1], "unix"))
        return unix_program(argc - 2, argv + 2);
    if (argc >= 3 && !strcmp(argv[1], "link"))
        return open_link(argv[2]);
    if (argc >= 4 && !strcmp(argv[1], "flash"))
        return flash(argv[2], atoi(argv[3]));
    if (argc >= 2 && !strcmp(argv[1], "game"))
        return game(argc, argv);
    if (argc >= 2 && !strcmp(argv[1], "cursor"))
        return cursor_window(argc >= 3 && !strcmp(argv[2], "hide"));
    if (argc >= 2 && !strcmp(argv[1], "access"))
        return show_access();
    if (argc >= 2 && !strcmp(argv[1], "theme"))
        return show_theme();
    if (argc >= 2 && !strcmp(argv[1], "tone"))
        return wave_out();
    if (argc >= 2 && !strcmp(argv[1], "record"))
        return wave_in();
    out("usage: wintest hello | write PATH TEXT | read PATH | net HOST PORT | window RRGGBB | d3d11 RRGGBB | mf FILE RRGGBB | dshow FILE | script | text HEX... | unix PATH ARGS... | link URL | flash RRGGBB SECS | tone | record | theme");
    return 2;
}
