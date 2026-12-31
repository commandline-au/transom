# Web pages with Quill

Quill is Transom's scripting language. If you wrote `.vbs`, `.hta` or classic
ASP pages on Windows, it does those jobs here: scripts with windows, scripts
that run quietly, and web pages with code in them.

This chapter is for people who write scripts. The language itself is described
in Quill's own guide: open **qupid** from the start menu, and choose **Help**,
**Quill language reference**.

## Run a script

Double-click a `.qll` file. Right-click it for **Edit with qupid** and **Check
for errors**.

| In Terminal | What it does |
|---|---|
| `quill report.qll` | runs a script |
| `quill --check report.qll` | looks for mistakes without running it |
| `quill report.qll --log log.txt` | runs it and keeps a log |
| `qllc report.qll` | runs it without windows |

Windows paths work in scripts. `C:\users\anyone\Documents\x.txt` is your own
Documents folder, `C:\Programs\X` is a Windows program's folder, and `D:\x` is
on drive D:.

Scripts follow your light or dark mode and colour, unless they ask for a theme.

## Write one in qupid

**qupid** is Quill's editor. It has tabs, completion, errors underlined as you
type, and **F3** to run the script or what you've selected. It also opens SQLite
databases (`.sl3`, `.sqlite`, `.sqlite3`, `.db3`): double-click one to edit its
tables, import and export CSV or Excel, and run SQL.

**Tools**, **AI connections...** lets an AI app check and run your scripts and
read your databases. It's off until you allow it. It can use only its own
folder, `Documents\qupid\ai`, and folders you list.

## Put pages on your network

Pages that run are called *Quill Server Pages*, and end in `.qsp`.

1. In **Settings**, **Server roles**, turn on **Web role** and **Web pages
   (Quill Server Pages)**. Press **Apply**, and restart.
2. Put your pages in `C:\Users\Public\Website`.
3. Open `http://NAME` in a browser on your network, with this computer's name.

`default.qsp` is a folder's first page, and comes before `index.html`. The role
itself is described in [Server roles](servers.md).

## Start from a ready-made site

```
transom web new-site blog
```

- **blog**: posts, with comments from visitors. The first person to visit sets
  it up and becomes its administrator.
- **board**: a bulletin board. Anyone can join, and the first to join is its
  administrator.

**Visit it yourself first**, so that the administrator is you. Files already in
the folder are kept. The sites are small, and made to be read and changed. The
title is in `head.inc`.

## Write a page

```
<!--#include file="head.inc" -->
<% length who $40;
   who = request.query('name'); %>
<% if who = '' then do; %>
  <form><input name="name"> <button>Go</button></form>
<% end; else do; %>
  <p>Hello, <%= who %>.</p>
<% end; %>
```

| In the page | What it does |
|---|---|
| `<% ... %>` | runs Quill statements |
| `<%= value %>` | writes a value, made safe for a page. Text a visitor typed can't become part of the page. |
| `<%== value %>` | writes it exactly as it is, for HTML you made yourself |
| `<!--#include file="menu.inc" -->` | puts another file here. `virtual=` starts from the site's top folder. Up to 8 deep. |

`proc print` writes its table into the page. `put` writes to the log, which
`transom log web-pages` shows.

## The objects

| Object | What it has |
|---|---|
| `request` | `query(name)`, `form(name)`, `value(name)` for either, `cookie(name)`, `header(name)`, `method`, `isform`, `path`, `url`, `querystring`, `ip` |
| `response` | `write(value, ...)`, `redirect(url)`, `end()`, `clear()`, `status`, `contenttype`, `cookie(name, value, days)`, `header(name, value)` |
| `session` | `get(name)`, `set(name, value)`, `has(name)`, `remove(name)`, `abandon()`, `id` |
| `server` | `htmlencode(text)`, `urlencode(text)`, `mappath(path)`, `site` |
| `members` | `signin(name, password)`, `signout()`, `current`, `signedin`, `inrole(role)`, `roles(name)`, `exists(name)`, `count`, `add(name, password, roles)`, `setpassword(name, password)`, `setroles(name, roles)`, `remove(name)`, `require(role)` |

Something that isn't there comes back as `''`. `redirect` and `end` stop the
page. `require` sends a visitor who isn't signed in, or hasn't the role, to your
`/signin.qsp`.

## Keep data

Each site has a SQLite database of its own, `App_Data\site.sl3`. Pages use it as
the library `site`:

```
<% proc sql;
      create table if not exists site.posts
         (id integer primary key, title text, body text);
   quit; %>
```

The site's members are kept there too. They aren't accounts on this computer and
can't sign in to it. Their passwords can't be read back, and have at least 8
characters.

Visitors can't download `App_Data`, or any `.qsp` or `.inc` file.

## When a page fails

On your home network, the browser shows the message and the line. If the site
has a domain, visitors see a plain error page. Either way, the details are in
`transom log web-pages`.

Two limits are in **Settings**, **Server roles**: **Web page time limit
(seconds)** stops a page after 30, and **Web pages' sessions (minutes)** forgets
a visitor 20 after their last page.

## Move from Windows Quill

Your scripts run as they are. Start qupid once: it brings over your settings,
recent files and open tabs from a Windows Quill you'd installed on Transom. You
can then uninstall the Windows one. Until you do, its actions stay in the
right-click menu, marked *(Windows)*.

## Allow only approved scripts

An organisation can stop scripts that nobody approved. An approved script is
signed with a key you trust, or sits unchanged in a folder you chose.

```
transom scripts keygen org.key
transom scripts sign report.qll --key org.key
```

Keep `org.key` secret. Put the text of `org.key.pub` in **Scripts: trusted
keys** in **Settings**, **Security**, and choose there who the rule is for.
Every script's run is then written to `transom log authd`.

**Scripts: approved folders** must be ones that only administrators can write
to. Transom doesn't check that.

## Limits

**Pages**

- **Your site isn't ready for the internet** if people can sign in to it or
  post. There's no protection yet against forged forms or against guessing
  passwords. Keep it on your home network.
- **Pages run one at a time.** A slow page keeps the next visitor waiting.
- **Forms can't upload files.** Ordinary forms can be up to 4 MB.
- **Restarting signs everyone out** of the site.
- **Classic ASP pages need rewriting.** The way of working is the same, and the
  language isn't: `||` joins text, `;` ends a statement, and you declare a
  variable before you use it.
- **Write comments as `/* ... */`.** One that starts with `*` ends at its first
  `;`.
- **Pages can't show windows or dialogs**, run background tasks, use the
  clipboard or attach another database. They can open files only in the site's
  folder.
- **A ready-made site works best at the top of the site**, not in a folder
  inside it.
- **Changes to the settings** take effect at the next start.

**Scripts and qupid**

- **Only Quill scripts run.** `.vbs`, `.js`, `.wsf` and `.hta` files don't.
- **`quill --register` does nothing**: `.qll` files already belong to Quill.
- **A window laid out to the exact pixel** may look slightly different, because
  the fonts are Transom's. The date picker is a calendar box.
- **To edit a cell in a grid**, double-click it or press **F2**. Typing alone
  doesn't start it. In a database sheet, **Add row** adds a row.
- **At the end of a script with background tasks**, Quill asks whether to wait
  for them or end them, instead of listing them. Tasks end with their script.
- **The rule about approved scripts** covers Quill only. It doesn't cover web
  pages, Python or shell scripts. An account that can run programs of its own
  could get round it: use it with limited accounts.
- **An administrator shell** isn't held by the rule.
