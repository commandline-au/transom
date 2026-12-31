# Jalousie, the browser

Jalousie is Transom's web browser. It blocks ads and trackers, forgets sites when
you leave them, and has no account to sign in to. If you'd rather use another,
Firefox, Chrome and others are in [the Software app](linux-apps.md).

## Find your way around

Tabs run along the top. Below them are back, forward, reload, the address bar, the
shield, the key for passwords, downloads, and the menu. The menu holds everything
else.

Type an address or a search in the address bar. Searches go to Brave Search. To
search somewhere else once, put a letter first: `w jalousie` looks it up in
Wikipedia.

| Letter | Searches |
|---|---|
| `g` | Google |
| `d` | DuckDuckGo |
| `b` | Bing |
| `w` | Wikipedia |
| `y` | YouTube |
| `m` | OpenStreetMap |

When you start Jalousie again, your tabs come back. Only the one you're looking at
loads. The rest wait until you choose them.

## Stay signed in to a site

**Jalousie forgets a site when you close its last tab**: its cookies go, so next
time you're signed out. That stops sites following you, and it may surprise you
the first time.

To stay signed in, press **Keep signed in** when the address bar offers it after you
sign in. Or select the icon at the left of the address bar, and choose
**Keep … cookies and sign-ins**. The same place stops keeping a site, or forgets it
at once.

## Ads, trackers and cookie boxes

The shield shows how many things it blocked on this page. If a page doesn't work,
select the shield and choose **Turn the shield off for** that site. The page loads
again.

Cookie boxes are answered *reject all* for you where possible. Boxes that only
offer *accept* are left for you to decide.

## Passwords

After you sign in to a site, Jalousie offers to save the password. Next time, click
in the name or password box and pick it from the list. It's never filled in until
you do.

When you make a new account somewhere, click in the password box and choose **Use a
strong password**.

**Passwords** in the menu lists what's saved. Showing or copying one asks for your
Transom password. To bring passwords from another browser, export them there as a
CSV file, choose **Import** here, and then delete the file: anyone can read it.

Saved passwords are locked with your Transom password. If someone resets it for
you, they're lost for good. **Export** keeps a copy, which isn't locked: store it
somewhere safe.

## Camera, microphone and screen sharing

When a site wants your camera or microphone, a question appears under the address
bar. Choose **Allow** or **Block**, and tick **Remember for this site** if you don't
want to be asked again. If you press Esc, the question waits behind an orange sign
in the address bar.

A camera or microphone sign shows while either is in use. **Settings** in the menu
lists the sites you've answered for, and **Remove** makes one ask again.

When you share your screen, Transom asks which one. While you're sharing, a
**Sharing** button shows in Jalousie and on the taskbar. Choose **Stop** on either.

For which call services work, see the table in
[Games](games.md).

## Read an article without the clutter

Press **F9**, or select the book at the right of the address bar. You get the text
and pictures alone. Press F9 again to go back.

## Use a site as an app

Open the site and choose **Install as an app…** in the menu. It gets its own window,
and its own place in the start menu and taskbar, and stays signed in. Links to other
sites open in the browser.

The app always starts at the page that was open when you installed it. Install it
from the site's home page, not from a document: for Word, open
`word.cloud.microsoft` first.

For two Gmail accounts, open each one and install it under its own name.

To change its icon, open its window's menu and use the **Icon** rows:

- **Site's**: the icon the site gives (shown if it gave one).
- **Scheme**: Jalousie's icon in your colour scheme's colour.
- **Colour**: Jalousie's icon on a tile of that colour, say blue for Word and
  green for Excel.
- **Picture…**: a picture of your own (PNG, JPEG or SVG, up to 4 MB). Transom keeps
  a copy, so the picture can be moved or deleted afterwards.

The start menu and taskbar show the new icon straight away.

To remove it, choose **Uninstall** in its window's menu.

## Download a file

When a page starts a download, Jalousie asks first, in the downloads panel: the
file's name, size and site. Press **Enter** (or choose **Save**) to save it in your
Downloads folder, **Save as…** to choose where, or **Cancel**. If the link opened a
new tab, that tab goes once you answer and you're back on the page you came from.
The number on the downloads button is how many are going or waiting for an answer.
To save downloads without being asked,
untick **Ask before each download** in the menu's **Settings**.

## Download a Windows program

When an `.exe` or `.msi` has downloaded, the downloads list offers **Install in a
bottle**. That installs it: see [Windows programs](windows-programs.md).

## Private windows

**New private window** keeps no history and no cookies once the last private window
closes. Downloads and bookmarks you make there stay. It doesn't hide you from the
sites you visit or from your internet provider.

## How it looks

In the menu, **Theme** follows Transom, or is always light or dark. **Websites**
decides whether sites are told you prefer a dark page: **As designed** shows them as
their makers meant, and **Dark mode** asks for their dark version.

## Keyboard shortcuts

| Keys | What they do |
|---|---|
| Ctrl+T, Ctrl+W | New tab, close the tab |
| Ctrl+Shift+T | Bring back the last closed tab |
| Ctrl+Tab, Ctrl+Shift+Tab | Next and previous tab |
| Ctrl+1 to Ctrl+8, Ctrl+9 | That tab, the last tab |
| Ctrl+Shift+A | Search the open tabs |
| Ctrl+L, Alt+D or F6 | The address bar |
| Alt+Left, Alt+Right, Alt+Home | Back, forward, the new tab page |
| F5, Ctrl+F5 | Reload, reload everything |
| Ctrl+F, F3 | Find on the page, find next |
| F9 | Reader mode |
| Ctrl+=, Ctrl+-, Ctrl+0 | Larger, smaller, normal size |
| Ctrl+N, Ctrl+Shift+N | New window, new private window |
| Ctrl+D, Ctrl+Shift+O | Bookmark this page, all bookmarks |
| Ctrl+Shift+B | Show or hide the bookmarks bar |
| Ctrl+H, Ctrl+J | History, downloads |
| Ctrl+P | Print, or save as PDF |
| Ctrl+U, F12 | The page's source, developer tools |
| F11 | Full screen |
| Alt+F | The menu |

Middle-click a tab to close it. Drag tabs to reorder them.

## The settings file

Some choices are only in `C:\Users\NAME\Settings\jalousie.ini`:

```ini
[jalousie]
; brave, duckduckgo, startpage, ecosia, qwant, bing, google,
; or an address with %s where the words go
search = brave
; forget sites when the browser closes instead of when their tab does
forget_sites = when-browser-closes
; how much memory Jalousie may use: 40%, 1500M or none
memory_limit = 40%

[keywords]
r = https://www.reddit.com/search/?q=%s
```

## Limits

- **Netflix, Disney+ and similar services don't play.** They need a closed component
  from Google that Jalousie doesn't include. Try another browser from the Software
  app.
- **Some videos don't play**, because the H.264 and AAC formats aren't included.
  YouTube works.
- **Microsoft Teams calls have sound but no video** for the same reason. Install
  Teams for Linux from the Software app for those.
- **Browser extensions aren't supported**, and there's no translation and no syncing
  with other devices.
- **Sites can't send notifications or ask where you are.** They're always refused.
- **Web pages can share a whole screen, not one window.** If you cancel, the call says
  that you stopped sharing.
- **A call that opens in a small window of its own** can use the camera only if you've
  already chosen Allow and Remember for that site. Otherwise open it in a tab.
- **Tabs you haven't looked at for five minutes are paused**, and catch up when you
  return. Tabs playing sound or using the camera aren't. A page that must ring, such
  as a chat, should stay in view or in its own window. A video player embedded from
  another site isn't recognised, so its sound can stop.
- **Certificates that had to be withdrawn suddenly** are known only from Transom's next
  update: Jalousie doesn't ask Google for them in between, as Chrome does.
- **When memory runs short, tabs you can't see are closed down** and load again when
  you choose them. What you'd typed in them is lost.
- **After a restart, tabs come back** without their Back history or half-filled forms.
  Private windows and apps' windows don't come back.
- **Closing Jalousie's window stops its downloads** without asking first.
- **A page can take one file at a time**, and no folders.
- **Tabs can't be dragged out, pinned or grouped**, and windows always open maximised.
- **Bookmarks are one list**, without folders, and can't be imported.
- **The address bar suggests but doesn't complete** what you type.
- **A password is offered only on the exact site it was saved on**, not on others
  belonging to the same company. One inside another site's frame isn't saved. To
  change a saved one, remove it and save it again.
- **Pick saved passwords with the mouse**: the arrow keys don't reach that list.
- **If a link in another program opens Jalousie**, it asks once for your Transom
  password before it unlocks saved passwords. Started from the start menu, it doesn't.
- **A copied password stays on the clipboard** until you copy something else.
- **Forms don't suggest** what you typed in them before.
- **Reader mode shows what's on the page when you press F9.** It can't read the rest of
  an article behind a paywall or on the next page, and it sometimes picks the wrong
  part.
- **The warning about dangerous sites covers pages you open**, not files a page
  downloads from elsewhere.
- **Ad lists are updated with Transom**, not daily.
- **A link opened from another program** opens a tab behind the window you're in, and
  Jalousie's taskbar button lights up.
