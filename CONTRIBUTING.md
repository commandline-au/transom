# Contributing to Transom

Transom is **open source, closed contribution**: the code is public under
the GPL for anyone to read, build, change and share, but code from outside
the project is not merged into it. Reports and ideas are very welcome, and
they are how Transom gets better.

## What we welcome

- **Bug reports**: GitHub Issues, or the no-account *Report a problem* form
  on the website. Say what you did, what you expected and what happened;
  attach a problem report (Settings, System, *Make a problem report*, or
  `transom report` in Terminal), after reading it: it is a plain text file
  and you choose what to send.
- **Ideas and questions**: GitHub Discussions.
- **Games and programs that do or don't work**: an Issue with the title,
  where it came from (Steam, GOG, its own installer) and what happened;
  `docs/compatibility.md` lists what has been tried.
- **Security problems**: never in a public Issue. See
  [SECURITY.md](SECURITY.md).

## What we don't accept

Pull requests with code, patches or translations. A pull request is closed
with thanks and a pointer here. If it fixes a bug, describe the bug (and
the fix, in words) in an Issue instead, and the fix is written in the
project from that description.

Why:

- **Nothing slipped in.** Every line in Transom is written or reviewed by
  the people who answer for it and who hold its signing keys. Outside
  code is a known way in for a backdoor (the 2024 xz attack came through
  a trusted contributor).
- **One copyright holder.** Command Line Automation holds the copyright
  in Transom's own code, so the licence can be kept or changed as the
  project needs (for example to add an exception for a library) without
  finding and asking every contributor.

This may be revisited once there is a community; accepting code from then
on would start with a contributor agreement.

## Forks

The GPL lets you fork, change and share Transom. Please give a fork a name
of its own: [TRADEMARKS.md](TRADEMARKS.md) says how the names Transom and
Jalousie may be used.
