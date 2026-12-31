# Quill Server Pages

Web pages written in Quill, served by Transom's Web role (roles.md, Web):
classic ASP's way of working, `<% %>` in an HTML page with Request,
Response, Session and Server objects, in Quill's language, and each site's
data and members in a SQLite database of its own. The maintainer's choices
(2026-11-24): the home network first, the internet later; classic ASP
style; SQLite with the site's own accounts. From the eighth update.

## Turning it on

As an administrator:

```
transom admin config set startup web yes
transom admin config set roles.web pages yes
```

then restart the computer (or `transom service restart generate`, `transom
service restart firewall`, `transom service restart web`). Settings has the
same switches on its Server roles page.

A page is a file ending in `.qsp` in the Web role's folder
(`C:\Users\Public\Website` by default). A folder's `default.qsp` is its page
when the address names only the folder, before its `index.html`. Every
other file is served as it is, as before.

| Setting (`[roles.web]`) | Default | Meaning |
|---|---|---|
| `pages` | `no` | The site's `.qsp` pages run |
| `session_minutes` | `20` | How long a visitor's session lasts after their last page (1 to 1440) |
| `page_seconds` | `30` | How long one page may run before it's stopped with an error (1 to 3600) |

## Ready-made sites

```
transom web new-site blog
transom web new-site board
```

copies a ready-made site into the Web role's folder (anyone signed in may:
the folder is the Public one). A file already there is kept, and the
command says which.

- **blog**: posts by its writers, newest first, with comments from
  visitors. The first visit offers to set it up: the name and password of
  its first member, its administrator, who writes and adds other writers
  (Members).
- **board**: a bulletin board. Anyone may join; the first member to join is
  its administrator, who can remove posts. Members start topics and reply.

Each is a few `.qsp` pages, two include files (`head.inc`, `foot.inc`) and
a style sheet that follows the visitor's light or dark mode: made to be
read and changed. The title ("My blog", "Our board") is in `head.inc`.

## A page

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

- `<% statements %>`: Quill statements, run where they stand. A block
  needs no `;` after its last statement.
- `<%= value %>`: the value written into the page **HTML-encoded** (`<`
  becomes `&lt;`), so text a visitor typed can't become part of the page.
  `<%== value %>` writes it as it is, for HTML the page made itself.
- `<!--#include file="menu.inc" -->` puts another file's text in its place,
  as ASP does (`file=` from the page's folder, `virtual=` from the site's
  top); only files of the site, up to 8 deep.
- `<%@ ... %>` (ASP's language line) is ignored.
- Methods (`method name(); ... end;`) and declarations anywhere in the page,
  as in a script. Everything else is Quill as in a script: `proc sql`,
  `query()`, functions and formats (quill.md and Quill's own manual).
- `proc print` writes its table into the page where it stands (a
  `<table class="qsp-print">`).
- `put` writes to the server's log (`transom log web-pages`).

## The objects

| Object | Members |
|---|---|
| `request` | `query(name)`, `form(name)` (a posted form's field), `value(name)` (the query, then the form, as ASP's `Request("name")`), `cookie(name)`, `header(name)`: text, `''` when missing; `method` (`GET`, `POST`), `isform` (a form was posted), `path`, `url`, `querystring`, `ip` (the visitor's address) |
| `response` | `write(value, ...)`; `redirect(url)` (ends the page); `end()` (ends it, sending what was written); `clear()`; `status` (200; set it, e.g. 404); `contenttype` (`text/html; charset=utf-8`); `cookie(name, value[, days])`; `header(name, value)` |
| `session` | `get(name)` (`''` when not set), `set(name, value)` (text or a number), `has(name)`, `remove(name)`, `abandon()`; `id` |
| `server` | `htmlencode(text)`, `urlencode(text)`, `mappath(path)` (a site path to the file's full path), `site` (the site's folder) |
| `members` | `signin(name, password)` (true when right; the visitor is then signed in), `signout()`, `current` (the member signed in, `''` for nobody), `signedin`, `inrole(role)`, `roles([name])`, `exists(name)`, `count`, `add(name, password[, roles])` (false if the name is taken), `setpassword(name, password)`, `setroles(name, roles)`, `remove(name)`, `require([role])` (a visitor not signed in, or not in the role, goes to the site's `/signin.qsp?return=...`) |

## Each site's data

A site's database is **`App_Data/site.sl3`** in its folder (the folder is
made when pages are switched on; the file the first time a page runs).
Pages use it as the library `site`:

```
<% proc sql;
      create table if not exists site.posts (id integer primary key, title text, body text);
   quit; %>
```

`App_Data`, `.qsp` and `.inc` files are never served as files (the server
answers 404), so neither the data nor a page's code can be downloaded,
whether pages are on or off.

**Members** live in the same database (table `qsp_members`): names, roles
(separated by spaces) and passwords kept only as salted hashes
(PBKDF2-SHA256, 210,000 rounds). Names are compared without case. A site's
members are its own: they aren't Transom accounts and can't sign in to the
computer. A password has at least 8 characters.

## How it runs

- **quill-pages** (in the quill package, `/usr/lib/quill/quill-pages`)
  runs the pages as the service `web-pages`, part of the Web role. Caddy
  serves the site's other files and passes it the `.qsp` requests; it
  listens on `127.0.0.1:8281` only.
- It runs as the Web role's account `web`, sandboxed (hardening.md): it
  reads the system and the site's folder and changes only `App_Data`. In a
  page, Quill's file functions reach only the site's folder, and dialogs,
  windows, background tasks, `open()`, the clipboard, `sysget()` and SQL's
  `ATTACH` are errors.
- A page is compiled once, and again when it or a file it includes
  changes.
- **Errors** show the message and the page's own line on the home network
  (as ASP's detailed errors), and go to `transom log web-pages`. With a
  domain (the internet), visitors see a plain error page instead.

## Quirks and limits

- **Pages run one at a time**, for all visitors: Quill's engine keeps some
  state shared between scripts. Fine for a home network; a slow page holds
  the next visitor's. A page that runs past `page_seconds` is stopped.
- **Sessions are kept in memory**: restarting the computer or the Web role
  signs everyone out, as ASP's in-process sessions did.
- **Quill's language, not VBScript**: `||` joins text, `;` ends a statement,
  `if ... then do; ... end;`, and a variable is declared before it's used.
  Classic ASP pages can't be copied in as they are. A `* comment;` ends at
  its first `;`: in pages use `/* ... */`.
- **`<%= %>` encodes**, where ASP's didn't (a difference, for safety).
- **Forms**: ordinary ones (`application/x-www-form-urlencoded`, up to
  4 MB). File uploads (`multipart/form-data`) aren't read yet.
- **The internet** is the next step, not this one. Before a site is opened
  to it: forms checked against requests from other sites (a token in each
  form), sign-in attempts limited per address, and session cookies marked
  secure.
- **A ready-made site in a folder inside the site**: its links lead to the
  site's top (`/`), so it works best in the site's folder itself.

Test: `role-qsp`.
