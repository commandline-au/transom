# Recipes and the build system

Everything that ships in Transom is compiled from source by a recipe in
`recipes/<name>/recipe.ini`. Recipes use the [Transom INI format](ini-format.md).
Patches sit beside the recipe, so all of the build is visible in the
repository.

## Commands

Run these from WSL in the repository folder. Each one runs inside the build
container.

| Command | What it does |
|---|---|
| `tools/tb container` | builds the container (`build/Dockerfile`), an Arch Linux snapshot with compilers and QEMU |
| `tools/tb tools` | compiles `tbuild` and `tvm` and runs their unit tests |
| `tools/tb list` | recipes, versions, built or not |
| `tools/tb build zlib` | builds zlib and anything it needs that isn't built yet |
| `tools/tb build zlib --verify` | builds twice and fails unless both results are byte-for-byte identical |
| `tools/tb build zlib --tests` | also runs the package's own test suite |
| `tools/tb build linux --resume` | after a build failed late (in the install steps, say), fixes to `script` are tried in the tree it left: the script runs again without unpacking, patching or `prepare`, so only unfinished work is redone. A fix to `prepare` or to a patch needs a full build. |
| `tools/tb build zlib --force` | rebuilds even if nothing changed |
| `tools/tb upstream` | each recipe against the Arch snapshot and Arch today, with the Arch security tracker's advisories for it |
| `tools/tb sources live` | the source of every package `image/live.ini` ships, one archive each, in `out/live-sources` (see [Sources of a release](#sources-of-a-release)) |
| `tools/tb arch zlib` | prints the Arch PKGBUILD that the recipe follows |
| `tools/tb fetch all` | downloads and checks every source |
| `tools/tb shell` | a shell inside the build container |

Build trees, caches and packages live in `~/transom-work` on WSL's own disk:

| Folder | Holds |
|---|---|
| `cache/sources` | downloads, checked against the recipe hashes |
| `cache/git` | git mirrors |
| `build/<name>` | the last build of each recipe, including `build.sh` and `build.log` |
| `pkgs/<name>` | the result: archives, `manifest.ini`, `files.txt` |

## How a build works

1. **Up-to-date check.** The build key is a hash of the recipe folder,
   `recipes/defaults.ini`, the container snapshot and the keys of all
   dependencies. If it matches the last build, nothing happens.
2. **Build tools** named in `[depends] tools` are installed from the Arch
   snapshot. They are used for building only and never shipped.
3. **Dependencies are installed.** Our own builds of every dependency are
   unpacked over the container. Everything is then compiled and linked against
   *our* versions, not Arch's.
4. **Sources are fetched and checked.**
   - **Signature:** on first download, the upstream PGP signature is checked
     against keys vendored in `recipes/keys/<FINGERPRINT>.asc`. These are the
     same keys Arch lists, reviewed in git and never fetched at build time.
   - **Hash:** every download is checked against the recipe's
     `sha256`/`sha512`.
   - **Git sources:** these are pinned to a commit. If a `tag` is given, it
     must still point at that commit, and with `keys` its signature is
     checked too.

   The sources are then unpacked and the recipe's patches applied in order.
5. **The build script runs.** `tbuild` writes `build.sh` from the recipe and
   runs it as the unprivileged `builder` user, never root, with a clean
   environment.
6. **Files are split into packages:**
   - *runtime* goes into the Transom image.
   - *dev* (headers, static libraries, pkg-config files, `libfoo.so` linker
     names) is needed only to build other packages.
   - *doc* holds manuals.
   - *lang* holds message translations, which an image includes per
     language.
   - Folders the package installs empty (such as sshd's
     `usr/share/empty.sshd`) are kept in *runtime*. (Until 2026-10-18 they
     were dropped by mistake. Packages built before that get them at their
     next rebuild; openssh and dbus were rebuilt at once.)
7. **Binaries are stripped**, deterministically. **setuid/setgid bits are
   removed** from every file the recipe doesn't list under `[split] setuid`,
   so no program gains privileges without it showing in a recipe.
8. **Library check.** Every shared library a runtime file needs must be
   provided by the package itself or by one of its `[depends] run` recipes.
   This catches features quietly picked up from the build container, for
   example something linking against Arch's systemd. That would otherwise
   only show up as a missing library on a real Transom system.
9. **Packing.** Archives are packed reproducibly: sorted names, owner root,
   every timestamp set to the snapshot date (`SOURCE_DATE_EPOCH`), zstd -19.

## Recipe format

```ini
[package]
name = zlib                 ; must match the folder name
version = 1.3.2
release = 1                 ; bump for a rebuild with the same version
summary = Compression library implementing deflate
licence = Zlib              ; SPDX expression
homepage = https://www.zlib.net/
arch = zlib                 ; Arch package we follow ("none" if not tracked)
arch_version = 1:1.3.2-4    ; the Arch release this recipe follows

[source]
url = https://.../zlib-${version}.tar.xz      ; ${name} and ${version} expand
sha512 = ...                                   ; or sha256 =; copy Arch's when it has one
signature = https://.../zlib-${version}.tar.xz.sig   ; checked on first download
keys = 5ED46A6721D365587791E2AA783FCD8E58BCAFBA       ; allowed signers (recipes/keys/)
signed = uncompressed                          ; kernel.org style: the .sig covers the .tar
patches = fix-a.patch, fix-b.patch             ; files in this folder, applied with patch -p1
; a url that isn't an archive (.tar.*, .tgz, .zip), a font file say, is
; copied into the source folder as it is

; or a git source:
; url = git+https://gitlab.com/procps-ng/procps.git
; tag = v${version}
; commit = 66b48a37...   (the tag must point here; with keys, its signature is checked)

; or a sister project's repository (a folder with .git next to this one,
; which tools/tb mounts read-only at /projects/<folder>), pinned to a commit:
; url = git+file:///projects/Jalousie
; commit = 736e3d4e...

; or Transom's own code from this repository:
; local = Cargo.toml, Cargo.lock, src

[source.extra]              ; more sources: copied to $EXTRA, not unpacked
url = ...
sha256 = ...

[depends]
tools = meson, nasm         ; Arch packages needed only to build
build = zlib                ; our recipes needed only to build
run = glibc                 ; our recipes needed at run time (and to build)

[build]
style = autotools           ; autotools | meson | cmake | make | custom
configure = --disable-foo   ; extra options for the style's configure step
prepare = ...               ; script run in the source folder before building
script = ...                ; the whole build (style = custom)
post_install = ...          ; script run after installing into $DEST
check = make test           ; test command, run with --tests
out_of_tree = yes           ; autotools: configure in $BUILD, not the source folder
strip = no                  ; keep symbols
jobs = 1                    ; limit parallel jobs

[flags]                     ; override or add to recipes/defaults.ini
cflags_extra = -ffat-lto-objects

[split]                     ; added to the defaults' patterns
dev = usr/lib/*.o
keep = usr/lib/libfoo.a     ; keep in runtime even though a dev rule matches
setuid = usr/bin/foo        ; may keep its setuid/setgid bit (otherwise removed)
```

(The `;` notes above are for explanation only. Real recipes put comments on
their own lines.)

Some notes on the format:
- Unknown sections or settings are errors, so a typo can't silently do
  nothing.
- **Meson builds turn every optional feature off** (`--auto-features=disabled`).
  A recipe turns on what Transom wants, one feature at a time, so nothing
  arrives just because the build container happened to have a library.
- **Merged /usr:** packages install under `usr/` (and `etc/` for default
  config). Files at `bin/`, `lib/` or `sbin/` are an error.

### Script environment

| Variable | Meaning |
|---|---|
| `$SRC` | unpacked main source (scripts start here) |
| `$BUILD` | empty folder for out-of-tree builds |
| `$DEST` | install root (`make DESTDIR="$DEST" install`) |
| `$EXTRA` | extra sources |
| `$RECIPE` | the recipe folder |
| `$JOBS` | parallel jobs: one per CPU, at most one per 1.5 GB of available memory (set `TRANSOM_JOBS=n` before `tools/tb` to choose) |
| `$NAME`, `$VERSION`, `$RELEASE` | from `[package]` |
| `$CFLAGS`, `$CXXFLAGS`, `$LDFLAGS`, `$RUSTFLAGS` | compiler flags |
| `$SOURCE_DATE_EPOCH` | the snapshot date, for reproducible timestamps |

Scripts run with `set -euo pipefail` and `LC_ALL=C.UTF-8`, `TZ=UTC`,
`umask 022`.

## Following Arch

Each recipe records the Arch release it follows (`arch_version`). The build
container is pinned to one Arch Linux Archive snapshot (`build/Dockerfile`,
`SNAPSHOT`). Keeping the two equal means the headers the container compiles
against match the versions we build.

To move forward:

1. Bump `SNAPSHOT` and run `tools/tb container`.
2. Run `tools/tb upstream`. It lists every recipe whose followed release now
   differs from the snapshot.
3. For each one, read the new PKGBUILD (`tools/tb arch <name>`). Carry over
   version, hashes and patches (vendored into the recipe folder), then
   rebuild.

**When:** once a quarter, and before every release (decided 2026-12-14;
not monthly). Each time, run `tools/tb upstream` and move the snapshot and
the recipes forward as above. A security fix found in between is not kept
for the next quarter: it is taken at once, as a patch update.

### Security advisories

`tools/tb upstream` also reads the
[Arch Linux security tracker](https://security.archlinux.org) (its list of
advisory groups, `issues/all.json`, fetched once per run). Under each
recipe that follows an Arch package it shows every group for that package
that is either fixed in a later Arch release than the one the recipe
follows, or not fixed at all yet:

```
libxml2   2.15.4-1   2.15.4-1   2.15.4-1   current
    security: AVG-2898 (High, Vulnerable): CVE-2025-6170, CVE-2025-49796, CVE-2025-49795 and 1 more; no fix in Arch yet (affected 2.14.4-1)
```

- Versions are compared as pacman compares them (`epoch:version-release`).
- Groups the tracker marks "Not affected" are left out.
- Some groups have stayed open in the tracker for years after upstream fixed
  them (an OpenSSL 1.1.1 issue still shows against OpenSSL 4). Check each
  "no fix in Arch yet" line against the CVE before acting on it.
- Only recipes that follow an Arch package (`arch =`) are checked. Transom's
  own programs, Jalousie and Quill are not in the tracker.
- If the tracker can't be reached, the report says so in one line and
  carries on without advisories.

When adding a recipe, leave the hash out the first time. `tools/tb fetch
<name>` checks the signature and then stops, printing the hash to add.

Only one build of a recipe can run at a time (a lock in
`~/transom-work/locks`). A second one stops straight away instead of sharing,
and wrecking, the build folder.

**Our libraries must stay drop-in replacements for Arch's.** When a recipe
is built, our builds of its dependencies are unpacked over the build
container, replacing Arch's copies, while Arch's own tools keep running
there. So a library we build with a narrower set of features than Arch's
can break an Arch tool that links it. This happened with LLVM: built with
only the X86 and AMDGPU targets, it broke Arch's `rustc` (which Mesa's
build needs), so LLVM is now built with all of Arch's targets. When
trimming a library's features, check that no build tool links it.

Where Arch fetches patches from a forge's generated `.patch` URL, we keep a
copy in the recipe folder. Those generated files can change over time even
when the change they describe does not (this has already happened with
zlib's), so a vendored copy keeps the build stable and reviewable.

## Sources of a release

GPL, LGPL and AGPL need the source of every package we ship to be
published with each release. `tools/tb sources live` collects it:

- **What goes in:** every package the image ships, found the same way
  `tools/tb image live` finds them: the image's packages (with its base
  image's), everything they need at run time, the initramfs program and the
  non-free firmware pack's packages.
- **Where:** `~/transom-work/out/live-sources/`, emptied first. One archive
  per package, `<name>-<version>-<release>-source.tar.zst`, holding:
  - `recipe/`: the recipe folder (`recipe.ini`, patches, files), and
    `defaults.ini`, the build flags every recipe shares;
  - `sources/`: every upstream source the recipe names, as downloaded. A
    source not in the cache yet is fetched first, with its signature and
    hash checked as for a build. A git source is a tar of the pinned commit
    (`git archive`), not the repository;
  - `local/`: for Transom's own programs (`local =`), those paths of this
    repository, without build folders (`target/`) or `.git`;
  - `README.txt`: what each folder is, the snapshot, and the repository's
    commit.
- **The index:** `SOURCES.txt` lists every package: version, archive, size
  in bytes, sha256 and licence, or why there is no archive. `SHA256SUMS`
  has the archives' hashes for `sha256sum -c`.
- **Files published beside an archive** (`[published.<id>]` in a recipe):
  the corresponding source of a ready-made binary the package ships, which
  the build never downloads. Jalousie uses a ready-made CEF build, and
  libcef.so holds LGPL code (FFmpeg, parts of Blink), so Chromium's source
  and CEF's are published with it. Each is fetched and checked like a
  source (`url`, `sha256` or `sha512`) and copied as it is, as
  `<name>-<version>-<release>-<file>` (`file =`, else the downloaded
  file's name), with its `licence` (for `SOURCES.txt`, a row named
  `jalousie (chromium)`) and a `note` (for the package's `README.txt`).
  Only an open-source package's are published. Changing these sections
  changes the recipe's build key, so the package builds again once.
- **Size:** GitHub Releases takes files under 2 GiB. An archive or
  published file that would be bigger is left out and the command fails,
  naming it. Archives are not split; trim what the recipe fetches instead.
  Chromium's source (2.0 GB, the "lite" tarball) is close: when a
  Chromium release passes 2 GiB, it needs splitting (a decision then).

**What isn't published, and why:**
- Packages whose licence isn't an open-source one are listed in
  `SOURCES.txt` as "not published: <licence>", with no archive: Quill
  (closed freeware), linux-firmware, intel-ucode and the NVIDIA driver.
  The check reads the recipe's `licence`: every part joined by AND must be
  an open-source licence (one choice of each OR is enough). A licence it
  doesn't know counts as not open, so a new recipe with an unusual licence
  shows up in the list rather than being published by guesswork; add it to
  the list in `src/tbuild/src/sources.rs` once checked.
- Rust crates and NuGet packages that builds download (Transom's own
  programs, Jalousie, Quill) are not in the archives. The `Cargo.lock` in
  the archived source names every crate with its checksum.
- GRUB and systemd-stub come from the build container's Arch packages, not
  from recipes ([licences](licences.md), "From the build environment"), so they
  have no archive here.
- Recipes needed only to build (`[depends] build`) are not in the set, even
  when a static library of theirs ends up inside a shipped program.
