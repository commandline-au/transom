# For organisations

A Transom computer can join an Active Directory domain. People then sign in with
their work accounts, and you can manage settings from one place.

If you use one or two computers at home, you don't need this chapter.

## Join a domain

The computer's DNS server must be the domain's, which an office network usually
arranges. In Terminal:

```
transom admin domain join corp.example.com --user Administrator
```

It asks for the domain administrator's password, then for approval on this
computer. `transom domain` shows how things stand, and
`transom admin domain leave --user Administrator` takes the computer out again.
People's folders are kept.

## Who can sign in

Anyone in the domain. On the sign-in screen, choose **Other user** and type the
name (`alice` or `CORP\alice`) and password.

Their type of account comes from their groups, set in **Settings**, **System**
or the `[domain]` section of [system.ini](settings-file.md):

| Setting | Starts as | People in these groups are |
|---|---|---|
| `administrators` | `Domain Admins` | administrators |
| `standard` | none | standard accounts |
| everyone else | | limited accounts |

Groups are read at each sign-in. Someone who has signed in before can sign in
again with the domain out of reach, unless you set `offline_sign_in = no`.

If the domain gives someone a home folder, it shows as drive H:. `home_drive`
changes the letter, or turns it off with `none`.

## Manage computers from the domain

Transom doesn't read Windows Group Policy. Instead, you publish a settings file,
signed with your own key, and every Transom computer in the domain follows it.

**Set it up once**, on any Transom computer:

```
transom managed keygen org.key
transom managed sign settings.ini --key org.key
```

Keep `org.key` secret and safe. In the domain's SYSVOL, make a folder named
`transom`, and put three files in it: `org.key.pub` renamed to `key.pub`,
`settings.ini`, and `settings.ini.sig`.

`settings.ini` is written like [system.ini](settings-file.md). For example:

```ini
[domain]
administrators = Domain Admins, IT
standard = Staff
[limited]
allowed_drives = 0951:1666
[updates]
url = https://intranet.example.com/transom/update
[managed]
refresh = 1h
inventory = \\fileserver\inventory$
```

Sign the file again after every change. Computers refuse one whose signature
doesn't match, and keep the last good one.

**On each computer**, joining the domain accepts your key if it's there. If you add
the key later, run `transom admin managed pin`. The computer then fetches the
settings when it starts and every hour. What you set can't be changed on it:
Settings says *set by your organisation*.

With `inventory` set, each computer writes a hardware report there once a day.

| Command | What it does |
|---|---|
| `transom managed` | shows the key, the last fetch and what's locked |
| `transom admin managed sync` | fetches the settings now |

## Allow only chosen programs

For Windows programs, see *For a school, shop or office* in [Staying
safe](safety.md). For Quill scripts, **Settings**, **Security** has **Scripts
(Quill)**, which can allow only signed or approved ones: see [Web pages with
Quill](web-pages.md).

## Limits

- **Entra ID (Azure AD) isn't supported**, only Active Directory on your own
  servers, and Samba domains.
- **A local account wins over a domain one of the same name.** Rename one of them.
- **A domain password can't be changed on Transom**, even when it has expired. Use a
  Windows computer, or ask whoever runs the domain.
- **SSH is for local accounts only** on a computer in a domain.
- **People from the domain aren't listed** on the sign-in screen or in Settings.
- **Signing in can take a minute or more** when the domain's DNS answers but its
  servers don't.
- **An administrator of the computer can still change anything** from an
  administrator shell. Management keeps honest computers consistent. It doesn't
  hold out against their own administrators.
- **Most settings apply from the next start.** Rules for drives apply at once.
