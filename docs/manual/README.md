# The manual's chapters

These are the user manual: a guide for the people who use Transom.
`tools/tb manual` makes it one page (`docs/index.html`), and the website
splits that page by chapter. The other files in `docs/` are the project's own
engineering notes: how things are built, why, and their history.

A change that a person can see goes in both: the notes say how it works, the
chapter says what to do.

## Who it's for

Someone who knows Windows, has just moved to Transom, and has never used
Linux. They arrive with a task or a problem, not to read from start to end.

## What goes in

- What a person can do, and how: the exact buttons and pages, in order.
- What Transom does on its own that they will notice.
- **Every limit and difference from Windows a person can meet**, said plainly
  and with a way round it if there is one. This rule has no exceptions: a limit
  may be reworded or moved, never quietly dropped.
- Commands and settings for people who want them, after the ordinary way.

## What stays out

- History: when something was added, what earlier versions did, what was found
  and fixed. Write what is true now. No release names, no dates.
- The people and machines behind it: the maintainer, the test computers, the
  tests, design decisions and their reasons, unless the reason helps the reader
  choose.
- How it works inside, unless it explains something they will see.

## How it's written

- Short sentences, one idea each. "You", active voice, present tense.
  Australian spelling. Contractions are fine.
- Say what to do first, then why. Put the warning before the step it's about.
- Headings name the task ("Remove a program"), in sentence case.
- Buttons, pages and menu items in **bold**, exactly as they appear on screen.
  Steps are numbered, everything else isn't.
- **Check every button, page and command against the source**, not the notes:
  `src/transom-desktop/ui/*.slint` and the program's own `.rs` files. The notes
  are sometimes out of date. Menu items that open a window end in `…`.
- Explain a term the first time, or don't use it. "Bottle" is our word: say
  what it is where it's used.
- Don't promise, boast or apologise. Don't write "simply", "just" or "easy".
- Each chapter ends with `## Limits`, a list.

## What the page maker understands

`#` for the chapter, `##` and `###` for sections; paragraphs; lists with `- `
or `1. ` (no lists inside lists); tables; fenced code; `code`, **bold**,
*emphasis*; `[words](chapter.md)` for another chapter (the whole chapter: no
anchors); a picture on a line of its own, from `../screenshots/`.
