# Transom INI format

Every Transom configuration file, build recipe and test script uses this one
format. One parser reads them all: `src/transom-ini`.

```ini
; A comment. Comments are whole lines starting with ; or #.
[section]
key = value
; Names are letters, digits, '_', '-' and '.'

[services.sshd]
command = /usr/bin/sshd -D
script =
    echo first line
    echo second line
```

## Rules

- **Sections:** `[name]`. Names may contain dots (`[roles.web]`) to group
  related sections. A key before the first section belongs to the unnamed
  section `""`.
- **Keys:** `key = value`. The key and the value are trimmed. Section and key
  names may contain `A-Z a-z 0-9 _ - .` and are **matched without regard to
  case**, as in Windows INI files. Files keep the original spelling.
- **Comments:** only *whole lines* starting with `;` or `#`, which may be
  indented. There are no end-of-line comments, so `a = b ; c` gives the value
  `b ; c`. This is deliberate: commands and passwords may contain `;` and `#`.
- **Multi-line values:** lines that start with a space or tab, directly after
  a key, continue that key's value. Lines are joined with newlines, and the
  common indentation is removed. A value may start on the line after
  `key =`. Blank lines inside the value are kept, provided more indented
  lines follow; blank lines at the end are dropped. Inside a multi-line
  value, an indented line starting with `#` or `;` is *part of the value*
  (scripts keep their comments). Only an unindented `;`/`#` line ends the
  value.
- **No repeats:** a key that appears twice in one section is an error, and so
  is a section that appears twice in one file. This catches copy-paste
  mistakes, which Windows would otherwise silently ignore.
- **Files:** UTF-8 (a leading BOM is accepted). Windows (CRLF) and Unix (LF)
  line endings are both fine, so Notepad on Windows can edit Transom files.
- **Errors** name the file and line, e.g.
  `system.ini:14: key 'memory' already set on line 9`.

## Value types

Values are text. The program reading a key decides its type and reports a
clear error if the text doesn't fit.

| Type | Accepted | Example |
|---|---|---|
| yes/no | `yes no true false on off 1 0` (any case) | `enabled = yes` |
| number | decimal integer, optional `-` | `cpus = 4` |
| size | number + optional `K M G T` (binary, 1024), optional `B` | `memory = 512M` |
| duration | number + `ms s m h d`; a bare number means seconds | `timeout = 90s` |
| list | comma-separated; items trimmed, empty items dropped | `run = zlib, xz` |

## Layering

Some settings come from two places: defaults in the read-only system image,
and overrides in `/config`. For these, the files are *layered*. A key in a
later file replaces the same key from an earlier one, and the program
remembers which file and line every value came from. That record is what
`transom config show` prints.
