/* wv2test: a WebView2 program for the VM tests of the WebView2-compatible
 * runtime (docs/browser.md), using Microsoft's own loader
 * (WebView2Loader.dll, beside it) as every WebView2 program does.
 *
 *   wv2test version     WV2-VERSION <the runtime's version>, as the loader
 *                       finds it, or WV2-NONE <error>
 *   wv2test show URL    a window whose web view shows the page; prints
 *                       WV2-ENVIRONMENT, WV2-CONTROLLER, then WV2-TITLE
 *                       <title> as the title changes; ends after 60 s
 *   wv2test pages       what Quill's document control uses: a page given
 *                       as text, its style sheet from a folder mapped to
 *                       https://wv2.test/ (the program's own), messages
 *                       both ways (WV2-MESSAGE <json>), a script's value
 *                       (WV2-SCRIPT <json>), the page's own navigation
 *                       cancelled (WV2-CANCELLED <address>), zoom
 *                       (WV2-ZOOM <factor>, also from the page's zoom
 *                       keys), a download (wv2-download.txt), a second
 *                       page making CanGoBack true (WV2-CAN-GO-BACK);
 *                       WV2-PROFILE <name> <scheme> (the profile, its
 *                       colour scheme set to light: 1);
 *                       WV2-PAGES-DONE at the end; then accelerator keys
 *                       (WV2-KEY <key> [ctrl]), Ctrl+K taken by the program
 *   wv2test requests    what SASFlat Studio uses: every request to
 *                       https://wv2.app/ answered by the program (the page,
 *                       its style sheet, and a POST to /api/echo answered
 *                       later, through a deferral: WV2-ECHO <body>); a
 *                       page's new window given a second web view
 *                       (WV2-NEW-WINDOW <title>); WV2-REQUESTS-DONE
 *   wv2test winforms URL [gl]
 *                       the page hosted the way .NET's WinForms WebView2
 *                       control hosts it (StepBench, SASFlat Studio): in a
 *                       child window with WS_EX_TRANSPARENT that paints
 *                       nothing, filling a white top-level window; the
 *                       child, given the keyboard again whenever the window
 *                       is activated (as WinForms gives it back to the
 *                       active control), calls MoveFocus (WV2-FOCUS); the
 *                       window's moves call NotifyParentWindowPositionChanged;
 *                       ends after 10 minutes; with gl, the engine draws
 *                       with OpenGL (Mesa's software OpenGL in the VM, as
 *                       a graphics card would: Chromium's GPU process then
 *                       draws through a child window of its own), through
 *                       WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS
 *   wv2test gl-run PROGRAM.exe
 *                       starts another WebView2 program with the same
 *                       OpenGL switches in its environment; WV2-STARTED
 */
#include <windows.h>
#include <stdio.h>
#include <string>
#include <shlwapi.h>
#include "WebView2.h"

static void out(const char *fmt, ...)
{
    va_list a;
    va_start(a, fmt);
    vprintf(fmt, a);
    va_end(a);
    printf("\n");
    fflush(stdout);
}

static std::string utf8(const wchar_t *w)
{
    if (!w)
        return "";
    int n = WideCharToMultiByte(CP_UTF8, 0, w, -1, NULL, 0, NULL, NULL);
    std::string s(n > 0 ? n - 1 : 0, '\0');
    if (n > 1)
        WideCharToMultiByte(CP_UTF8, 0, w, -1, &s[0], n, NULL, NULL);
    return s;
}

// A COM handler calling a function (WebView2's completion and event
// handlers all have one method, Invoke).
template <class I, class... A> struct Handler : I {
    LONG refs = 1;
    HRESULT (*fn)(A...);
    explicit Handler(HRESULT (*f)(A...)) : fn(f) {}
    virtual ~Handler() {}
    HRESULT STDMETHODCALLTYPE QueryInterface(REFIID riid, void **o) override
    {
        if (riid == IID_IUnknown) {
            *o = this;
            AddRef();
            return S_OK;
        }
        *o = NULL;
        return E_NOINTERFACE;
    }
    ULONG STDMETHODCALLTYPE AddRef() override { return InterlockedIncrement(&refs); }
    ULONG STDMETHODCALLTYPE Release() override
    {
        LONG n = InterlockedDecrement(&refs);
        if (!n)
            delete this;
        return n;
    }
    HRESULT STDMETHODCALLTYPE Invoke(A... a) override { return fn(a...); }
};

typedef HRESULT(STDAPICALLTYPE *CreateEnvFn)(PCWSTR, PCWSTR, ICoreWebView2EnvironmentOptions *,
                                           ICoreWebView2CreateCoreWebView2EnvironmentCompletedHandler *);
typedef HRESULT(STDAPICALLTYPE *GetVersionFn)(PCWSTR, LPWSTR *);

static HWND window;
static std::wstring url;
static bool pages;    // the "pages" checks
static bool requests; // the "requests" checks
static bool winforms; // hosted as WinForms' control hosts it
static HWND host;     // winforms: the control's own window, the web view's parent
static ICoreWebView2Environment *env;
static ICoreWebView2Controller *controller;
static ICoreWebView2 *webview;

// Done once the second page is there and CanGoBack says so (not before:
// the program's first page has nothing to go back to).
static bool second_asked, second_page, went_back;

static void pages_done()
{
    static bool done;
    if (second_page && went_back && !done) {
        done = true;
        out("WV2-PAGES-DONE");
    }
}

static HRESULT title_changed(ICoreWebView2 *sender, IUnknown *)
{
    LPWSTR t = NULL;
    sender->get_DocumentTitle(&t);
    std::string title = utf8(t);
    out("WV2-TITLE %s", title.c_str());
    CoTaskMemFree(t);
    if (pages && title == "Second") {
        second_page = true;
        pages_done();
    }
    return S_OK;
}

static std::wstring wide(const char *s)
{
    int n = MultiByteToWideChar(CP_UTF8, 0, s, -1, NULL, 0);
    std::wstring w(n > 0 ? n - 1 : 0, L'\0');
    if (n > 1)
        MultiByteToWideChar(CP_UTF8, 0, s, -1, &w[0], n);
    return w;
}

static HRESULT script_done(HRESULT hr, LPCWSTR json)
{
    out("WV2-SCRIPT %s", SUCCEEDED(hr) ? utf8(json).c_str() : "failed");
    return S_OK;
}

static HRESULT message(ICoreWebView2 *sender, ICoreWebView2WebMessageReceivedEventArgs *args)
{
    LPWSTR json = NULL;
    args->get_WebMessageAsJson(&json);
    std::string m = utf8(json);
    CoTaskMemFree(json);
    out("WV2-MESSAGE %s", m.c_str());
    if (m == "\"ready\"") {
        sender->PostWebMessageAsJson(L"{\"echo\":42}");
        sender->ExecuteScript(L"1+2", new Handler<ICoreWebView2ExecuteScriptCompletedHandler, HRESULT, LPCWSTR>(script_done));
    } else if (m == "\"clicked\"") {
        second_asked = true;
        sender->Navigate(L"https://wv2.test/second.html");
    } else if (m == "{\"echo\":42}") {
        controller->put_ZoomFactor(1.5);
        // The page's own navigation, which the program cancels.
        sender->ExecuteScript(L"location.href='https://wv2.test/blocked.html'", NULL);
    }
    return S_OK;
}

static HRESULT starting(ICoreWebView2 *, ICoreWebView2NavigationStartingEventArgs *args)
{
    LPWSTR uri = NULL;
    args->get_Uri(&uri);
    std::string u = utf8(uri);
    CoTaskMemFree(uri);
    if (u.find("blocked") != std::string::npos) {
        args->put_Cancel(TRUE);
        out("WV2-CANCELLED %s", u.c_str());
        // A download (to Downloads), then a second page (history).
        webview->ExecuteScript(L"(() => { const a = document.createElement('a');"
                               L"a.href = URL.createObjectURL(new Blob(['downloaded'], {type: 'text/plain'}));"
                               L"a.download = 'wv2-download.txt'; document.body.append(a); a.click();"
                               L"setTimeout(() => chrome.webview.postMessage('clicked'), 1500); })()",
                               NULL);
    }
    return S_OK;
}

static HRESULT history(ICoreWebView2 *sender, IUnknown *)
{
    BOOL back = FALSE;
    sender->get_CanGoBack(&back);
    if (back && !second_asked)
        out("WV2-FAIL CanGoBack before a second page");
    if (back && !went_back) {
        went_back = true;
        out("WV2-CAN-GO-BACK");
        pages_done();
    }
    return S_OK;
}

// Accelerator keys from the page: Ctrl+K is the program's (the page
// doesn't get it); the modifiers must be as the page had them.
static HRESULT accelerator(ICoreWebView2Controller *, ICoreWebView2AcceleratorKeyPressedEventArgs *args)
{
    COREWEBVIEW2_KEY_EVENT_KIND kind;
    UINT vk = 0;
    args->get_KeyEventKind(&kind);
    args->get_VirtualKey(&vk);
    if (kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN)
        return S_OK;
    bool ctrl = GetKeyState(VK_CONTROL) < 0;
    out("WV2-KEY %u%s", vk, ctrl ? " ctrl" : "");
    if (vk == 'K' && ctrl)
        args->put_Handled(TRUE);
    return S_OK;
}

static HRESULT zoomed(ICoreWebView2Controller *c, IUnknown *)
{
    double z = 0;
    c->get_ZoomFactor(&z);
    out("WV2-ZOOM %.2f", z);
    return S_OK;
}

// ---- requests ----

static IStream *stream(const std::string &text)
{
    return SHCreateMemStream((const BYTE *)text.data(), (UINT)text.size());
}

static ICoreWebView2WebResourceResponse *answer(int status, const std::string &body, const wchar_t *type)
{
    ICoreWebView2WebResourceResponse *r = NULL;
    IStream *s = stream(body);
    std::wstring headers = std::wstring(L"Content-Type: ") + type + L"\r\nCache-Control: no-store";
    env->CreateWebResourceResponse(s, status, status == 200 ? L"OK" : L"Not found", headers.c_str(), &r);
    s->Release();
    return r;
}

static const char *app_page =
    "<!doctype html><html><head><meta charset=\"utf-8\"><title>Requests test</title>"
    "<link rel=\"stylesheet\" href=\"/style.css\"></head><body><script>"
    "fetch('/api/echo', {method: 'POST', body: 'posted text'}).then(r => r.text())"
    ".then(t => { chrome.webview.postMessage({echo: t}); window.open('/second.html', '_blank'); });"
    "</script></body></html>";

struct Late {
    ICoreWebView2WebResourceRequestedEventArgs *args;
    ICoreWebView2Deferral *deferral;
    std::string body;
};

static void CALLBACK answer_late(HWND, UINT, UINT_PTR id, DWORD)
{
    KillTimer(window, id);
    Late *l = (Late *)id;
    ICoreWebView2WebResourceResponse *r = answer(200, "echo:" + l->body, L"text/plain; charset=utf-8");
    l->args->put_Response(r);
    r->Release();
    l->deferral->Complete();
    l->deferral->Release();
    l->args->Release();
    delete l;
}

static HRESULT resource(ICoreWebView2 *, ICoreWebView2WebResourceRequestedEventArgs *args)
{
    ICoreWebView2WebResourceRequest *req = NULL;
    args->get_Request(&req);
    LPWSTR uri = NULL, method = NULL;
    req->get_Uri(&uri);
    req->get_Method(&method);
    std::string u = utf8(uri), m = utf8(method);
    CoTaskMemFree(uri);
    CoTaskMemFree(method);
    std::string path = u.substr(u.find('/', 8));
    ICoreWebView2WebResourceResponse *r = NULL;
    if (path == "/" || path == "/index.html")
        r = answer(200, app_page, L"text/html; charset=utf-8");
    else if (path == "/style.css")
        r = answer(200, "body{margin:0;background:#30a080}", L"text/css");
    else if (path == "/second.html")
        r = answer(200, "<!doctype html><title>Second window</title><body style=\"background:#a03080\">", L"text/html");
    else if (path == "/api/echo" && m == "POST") {
        // Answered later, as SASFlat Studio answers its API calls.
        IStream *content = NULL;
        req->get_Content(&content);
        std::string body;
        char buf[4096];
        ULONG n = 0;
        while (content && SUCCEEDED(content->Read(buf, sizeof buf, &n)) && n)
            body.append(buf, n);
        if (content)
            content->Release();
        Late *l = new Late{args, NULL, body};
        args->AddRef();
        args->GetDeferral(&l->deferral);
        SetTimer(window, (UINT_PTR)l, 500, answer_late);
    } else
        r = answer(404, "Not found", L"text/plain");
    if (r) {
        args->put_Response(r);
        r->Release();
    }
    req->Release();
    return S_OK;
}

static HRESULT request_message(ICoreWebView2 *, ICoreWebView2WebMessageReceivedEventArgs *args)
{
    LPWSTR json = NULL;
    args->get_WebMessageAsJson(&json);
    out("WV2-ECHO %s", utf8(json).c_str());
    CoTaskMemFree(json);
    return S_OK;
}

static HWND second;
static ICoreWebView2Controller *second_controller;
static ICoreWebView2NewWindowRequestedEventArgs *pending_window;
static ICoreWebView2Deferral *window_deferral;

static HRESULT second_title(ICoreWebView2 *sender, IUnknown *)
{
    LPWSTR t = NULL;
    sender->get_DocumentTitle(&t);
    std::string title = utf8(t);
    CoTaskMemFree(t);
    if (title == "Second window") {
        out("WV2-NEW-WINDOW %s", title.c_str());
        out("WV2-REQUESTS-DONE");
    }
    return S_OK;
}

static HRESULT second_made(HRESULT hr, ICoreWebView2Controller *c)
{
    if (FAILED(hr) || !c) {
        out("WV2-FAIL second controller %08lx", hr);
        return S_OK;
    }
    second_controller = c;
    c->AddRef();
    RECT r;
    GetClientRect(second, &r);
    c->put_Bounds(r);
    ICoreWebView2 *wv = NULL;
    c->get_CoreWebView2(&wv);
    EventRegistrationToken token;
    wv->add_DocumentTitleChanged(
        new Handler<ICoreWebView2DocumentTitleChangedEventHandler, ICoreWebView2 *, IUnknown *>(second_title), &token);
    wv->AddWebResourceRequestedFilter(L"https://wv2.app/*", COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL);
    wv->add_WebResourceRequested(
        new Handler<ICoreWebView2WebResourceRequestedEventHandler, ICoreWebView2 *, ICoreWebView2WebResourceRequestedEventArgs *>(
            resource),
        &token);
    pending_window->put_NewWindow(wv);
    pending_window->put_Handled(TRUE);
    window_deferral->Complete();
    window_deferral->Release();
    pending_window->Release();
    wv->Release();
    return S_OK;
}

// A page's new window: a second window with its own web view, made after
// the event (through a deferral), as SASFlat Studio does.
static HRESULT new_window(ICoreWebView2 *, ICoreWebView2NewWindowRequestedEventArgs *args)
{
    pending_window = args;
    args->AddRef();
    args->GetDeferral(&window_deferral);
    second = CreateWindowW(L"wv2test", L"wv2test second", WS_OVERLAPPEDWINDOW | WS_VISIBLE, 300, 200, 600, 400, NULL, NULL,
                           GetModuleHandleW(NULL), NULL);
    env->CreateCoreWebView2Controller(
        second, new Handler<ICoreWebView2CreateCoreWebView2ControllerCompletedHandler, HRESULT, ICoreWebView2Controller *>(
                    second_made));
    return S_OK;
}

static HRESULT controller_made(HRESULT hr, ICoreWebView2Controller *c)
{
    if (FAILED(hr) || !c) {
        out("WV2-FAIL controller %08lx", hr);
        PostQuitMessage(1);
        return S_OK;
    }
    out("WV2-CONTROLLER");
    controller = c;
    controller->AddRef();
    RECT r;
    GetClientRect(winforms ? host : window, &r);
    controller->put_Bounds(r);
    controller->get_CoreWebView2(&webview);
    EventRegistrationToken token;
    webview->add_DocumentTitleChanged(
        new Handler<ICoreWebView2DocumentTitleChangedEventHandler, ICoreWebView2 *, IUnknown *>(title_changed), &token);
    if (requests) {
        webview->AddWebResourceRequestedFilter(L"https://wv2.app/*", COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL);
        webview->add_WebResourceRequested(
            new Handler<ICoreWebView2WebResourceRequestedEventHandler, ICoreWebView2 *,
                        ICoreWebView2WebResourceRequestedEventArgs *>(resource),
            &token);
        webview->add_WebMessageReceived(
            new Handler<ICoreWebView2WebMessageReceivedEventHandler, ICoreWebView2 *,
                        ICoreWebView2WebMessageReceivedEventArgs *>(request_message),
            &token);
        webview->add_NewWindowRequested(
            new Handler<ICoreWebView2NewWindowRequestedEventHandler, ICoreWebView2 *,
                        ICoreWebView2NewWindowRequestedEventArgs *>(new_window),
            &token);
        webview->Navigate(L"https://wv2.app/index.html");
        return S_OK;
    }
    if (!pages) {
        webview->Navigate(url.c_str());
        return S_OK;
    }
    // The profile (ICoreWebView2_13), as .NET's CoreWebView2.Profile asks for
    // it (Quill's document control sets its PreferredColorScheme; without
    // ICoreWebView2_13 that was "Specified cast is not valid").
    ICoreWebView2_13 *wv13 = NULL;
    if (FAILED(webview->QueryInterface(IID_ICoreWebView2_13, (void **)&wv13)) || !wv13) {
        out("WV2-FAIL no ICoreWebView2_13");
    } else {
        ICoreWebView2Profile *profile = NULL;
        if (FAILED(wv13->get_Profile(&profile)) || !profile) {
            out("WV2-FAIL no profile");
        } else {
            LPWSTR name = NULL;
            COREWEBVIEW2_PREFERRED_COLOR_SCHEME scheme = COREWEBVIEW2_PREFERRED_COLOR_SCHEME_AUTO;
            profile->put_PreferredColorScheme(COREWEBVIEW2_PREFERRED_COLOR_SCHEME_LIGHT);
            profile->get_PreferredColorScheme(&scheme);
            profile->get_ProfileName(&name);
            out("WV2-PROFILE %s %d", name ? utf8(name).c_str() : "?", (int)scheme);
            CoTaskMemFree(name);
            profile->Release();
        }
        wv13->Release();
    }
    ICoreWebView2_3 *wv3 = NULL;
    if (FAILED(webview->QueryInterface(IID_ICoreWebView2_3, (void **)&wv3)) || !wv3) {
        out("WV2-FAIL no ICoreWebView2_3");
        return S_OK;
    }
    wchar_t dir[MAX_PATH];
    GetModuleFileNameW(NULL, dir, MAX_PATH);
    *wcsrchr(dir, L'\\') = 0;
    hr = wv3->SetVirtualHostNameToFolderMapping(L"wv2.test", dir, COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_ALLOW);
    wv3->Release();
    if (FAILED(hr))
        out("WV2-FAIL mapping %08lx", hr);
    webview->add_WebMessageReceived(
        new Handler<ICoreWebView2WebMessageReceivedEventHandler, ICoreWebView2 *, ICoreWebView2WebMessageReceivedEventArgs *>(
            message),
        &token);
    webview->add_NavigationStarting(
        new Handler<ICoreWebView2NavigationStartingEventHandler, ICoreWebView2 *, ICoreWebView2NavigationStartingEventArgs *>(
            starting),
        &token);
    webview->add_HistoryChanged(new Handler<ICoreWebView2HistoryChangedEventHandler, ICoreWebView2 *, IUnknown *>(history),
                                &token);
    controller->add_AcceleratorKeyPressed(
        new Handler<ICoreWebView2AcceleratorKeyPressedEventHandler, ICoreWebView2Controller *,
                    ICoreWebView2AcceleratorKeyPressedEventArgs *>(accelerator),
        &token);
    controller->add_ZoomFactorChanged(
        new Handler<ICoreWebView2ZoomFactorChangedEventHandler, ICoreWebView2Controller *, IUnknown *>(zoomed), &token);
    webview->NavigateToString(wide(
        "<!doctype html><html><head><meta charset=\"utf-8\"><base href=\"https://wv2.test/\">"
        "<link rel=\"stylesheet\" href=\"style.css\"><title>Pages test</title></head><body>"
        "<script>chrome.webview.addEventListener('message', e => chrome.webview.postMessage({echo: e.data.echo}));"
        "chrome.webview.postMessage('ready');</script></body></html>").c_str());
    return S_OK;
}

static HRESULT environment_made(HRESULT hr, ICoreWebView2Environment *env)
{
    if (FAILED(hr) || !env) {
        out("WV2-FAIL environment %08lx", hr);
        PostQuitMessage(1);
        return S_OK;
    }
    out("WV2-ENVIRONMENT");
    ::env = env;
    env->AddRef();
    hr = env->CreateCoreWebView2Controller(
        winforms ? host : window, new Handler<ICoreWebView2CreateCoreWebView2ControllerCompletedHandler, HRESULT,
                            ICoreWebView2Controller *>(controller_made));
    if (FAILED(hr))
        out("WV2-FAIL controller %08lx", hr);
    return S_OK;
}

// winforms: the control's window (Microsoft.Web.WebView2.WinForms.WebView2):
// WS_EX_TRANSPARENT, its WM_PAINT only validates, the keyboard given to it
// moves into the page (OnGotFocus), its size is the web view's.
static LRESULT CALLBACK host_proc(HWND h, UINT m, WPARAM w, LPARAM l)
{
    if (m == WM_PAINT) {
        PAINTSTRUCT ps;
        BeginPaint(h, &ps);
        EndPaint(h, &ps);
        return 0;
    }
    if (m == WM_ERASEBKGND)
        return 1;
    if (m == WM_SETFOCUS) {
        out("WV2-FOCUS");
        if (controller)
            controller->MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
    }
    if (m == WM_SIZE && controller) {
        RECT r;
        GetClientRect(h, &r);
        controller->put_Bounds(r);
    }
    return DefWindowProcW(h, m, w, l);
}

static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM w, LPARAM l)
{
    if (winforms && h == window) {
        // The form: the control fills it; activated, the active control
        // gets the keyboard back; moved, the web view is told.
        if (m == WM_SIZE && host) {
            RECT r;
            GetClientRect(h, &r);
            MoveWindow(host, 0, 0, r.right, r.bottom, TRUE);
        }
        if (m == WM_ACTIVATE && LOWORD(w) != WA_INACTIVE && host) {
            SetFocus(host);
            return 0;
        }
        if (m == WM_MOVE && controller)
            controller->NotifyParentWindowPositionChanged();
    }
    if (m == WM_SIZE && controller && h == window && !winforms) {
        RECT r;
        GetClientRect(h, &r);
        controller->put_Bounds(r);
    }
    if (m == WM_TIMER || m == WM_DESTROY) {
        PostQuitMessage(0);
        return 0;
    }
    return DefWindowProcW(h, m, w, l);
}

int main(int argc, char **argv)
{
    HMODULE loader = LoadLibraryW(L"WebView2Loader.dll");
    if (!loader) {
        out("WV2-FAIL no loader %lu", GetLastError());
        return 1;
    }
    if (argc >= 2 && !strcmp(argv[1], "version")) {
        GetVersionFn get = (GetVersionFn)GetProcAddress(loader, "GetAvailableCoreWebView2BrowserVersionString");
        LPWSTR v = NULL;
        HRESULT hr = get ? get(NULL, &v) : E_FAIL;
        if (FAILED(hr) || !v)
            out("WV2-NONE %08lx", hr);
        else
            out("WV2-VERSION %s", utf8(v).c_str());
        CoTaskMemFree(v);
        return 0;
    }
    if (argc >= 3 && !strcmp(argv[1], "gl-run")) {
        SetEnvironmentVariableW(L"WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
                                L"--ignore-gpu-blocklist --use-gl=angle --use-angle=gl");
        std::wstring cmd = L"\"" + wide(argv[2]) + L"\"";
        STARTUPINFOW si = {sizeof si};
        PROCESS_INFORMATION pi;
        if (!CreateProcessW(NULL, &cmd[0], NULL, NULL, FALSE, 0, NULL, NULL, &si, &pi)) {
            out("WV2-FAIL start %lu", GetLastError());
            return 1;
        }
        out("WV2-STARTED");
        WaitForSingleObject(pi.hProcess, INFINITE);
        return 0;
    }
    pages = argc >= 2 && !strcmp(argv[1], "pages");
    requests = argc >= 2 && !strcmp(argv[1], "requests");
    winforms = argc >= 3 && !strcmp(argv[1], "winforms");
    for (int i = 3; winforms && i < argc; i++) {
        if (!strcmp(argv[i], "gl"))
            SetEnvironmentVariableW(L"WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
                                    L"--ignore-gpu-blocklist --use-gl=angle --use-angle=gl");
    }
    if ((argc >= 3 && !strcmp(argv[1], "show")) || pages || requests || winforms) {
        if (!pages && !requests)
            url = wide(argv[2]);
        CoInitializeEx(NULL, COINIT_APARTMENTTHREADED);
        WNDCLASSW c = {};
        c.lpfnWndProc = proc;
        c.hInstance = GetModuleHandleW(NULL);
        // (A WinForms form is the colour of its controls, white here.)
        c.hbrBackground = winforms ? (HBRUSH)GetStockObject(WHITE_BRUSH) : CreateSolidBrush(RGB(0x40, 0x40, 0x40));
        c.lpszClassName = L"wv2test";
        RegisterClassW(&c);
        window = CreateWindowW(c.lpszClassName, L"wv2test", WS_OVERLAPPEDWINDOW | (winforms ? WS_CLIPCHILDREN : 0) | WS_VISIBLE,
                               100, 100, winforms ? 1100 : 800, winforms ? 650 : 600, NULL, NULL, c.hInstance, NULL);
        if (winforms) {
            WNDCLASSW hc = {};
            hc.lpfnWndProc = host_proc;
            hc.hInstance = c.hInstance;
            hc.lpszClassName = L"wv2host";
            RegisterClassW(&hc);
            RECT r;
            GetClientRect(window, &r);
            host = CreateWindowExW(WS_EX_TRANSPARENT, hc.lpszClassName, L"", WS_CHILD | WS_VISIBLE | WS_TABSTOP, 0, 0,
                                   r.right, r.bottom, window, NULL, c.hInstance, NULL);
            SetFocus(host);
        }
        SetTimer(window, 1, winforms ? 600000 : 60000, NULL);
        CreateEnvFn create = (CreateEnvFn)GetProcAddress(loader, "CreateCoreWebView2EnvironmentWithOptions");
        HRESULT hr = create(NULL, NULL, NULL,
                            new Handler<ICoreWebView2CreateCoreWebView2EnvironmentCompletedHandler, HRESULT,
                                        ICoreWebView2Environment *>(environment_made));
        if (FAILED(hr)) {
            out("WV2-FAIL create %08lx", hr);
            return 1;
        }
        MSG msg;
        while (GetMessageW(&msg, NULL, 0, 0) > 0) {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        if (controller)
            controller->Close();
        return 0;
    }
    out("usage: wv2test version | show URL | pages | requests | winforms URL [gl] | gl-run PROGRAM.exe");
    return 2;
}
