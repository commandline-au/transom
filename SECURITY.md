# Security policy

## Reporting a vulnerability

Please report security problems **privately**, so they can be fixed before
they are public:

- On GitHub: this repository's **Security** tab, *Report a vulnerability*
  (GitHub's private vulnerability reporting).
- Or by email to the security contact on the Transom website (also in its
  `/.well-known/security.txt`).

Include the Transom version (`transom update` shows the running system's
serial), what an attacker can do, and how to reproduce it. A proof of
concept helps; please don't test against other people's computers.

You'll get an answer within a week. Once a fix is out, the advisory names
you, if you wish.

## What happens next

1. The report is confirmed and its severity judged.
2. A fix is written in the project (outside code isn't merged:
   [CONTRIBUTING.md](CONTRIBUTING.md)).
3. The fix ships as a signed update to **everyone at the same time**: no
   one, paying or not, gets a security fix first. Computers with automatic
   updates on install it unattended.
4. An advisory is published on GitHub with the update.

## Supported versions

Security fixes go into the latest release. An installed Transom updates
itself to it (Settings, Updates); older releases don't get fixes of their
own.

## Scope

Transom's own code (init, desktop, compositor, authd and the other
`src/` programs), its recipes and build, its images and update signing.
Problems in a bundled component (the Linux kernel, Wine, Mesa and the
rest) are welcome too: they are fixed in Transom's build by a patch or a
newer version, and the component's own project is told where its policy
asks for that.
