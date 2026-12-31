//! tbuild: builds Transom packages from recipes. Runs inside the build
//! container; use tools/tb from Windows/WSL rather than calling it directly.

mod build;
mod fetch;
mod glob;
mod image;
mod manual;
mod recipe;
mod signing;
mod sources;
mod updates;
mod upstream;
mod util;

use util::{Paths, R};

const USAGE: &str = "\
usage: tbuild <command> [arguments]

  list                          recipes with their versions and build state
  order <recipe>...             build order, dependencies first
  fetch <recipe>... | all       download and check sources
  build-one <recipe> [--force] [--verify] [--tests] [--resume]
                                build one recipe (its dependencies must be built)
                                --verify builds twice and checks the results match
                                --tests runs the package's own test suite
                                --resume reruns the build script in the tree a
                                failed build left (no unpacking or prepare)
  deps <recipe>                 unpack the built dependencies of a recipe over
                                this container (for compiling by hand: tools/tb dev)
  image <name> [--tamper=N|P%,...]  build image/<name>.ini into an ISO
                                --tamper corrupts the system image at those byte
                                offsets or percentages after hashing (for tests)
  update <name> [--serial=N] [--broken|--new-loader]
                                the last built image as a signed update folder
                                (out/<name>-update); --broken signs one that can't
                                start, for the rollback test
  keygen <name>                 a new update signing key in /work/secrets
                                (secureboot-<name>: a Secure Boot one)
  keygen <name> --public=FILE.pem [--slot=9c]
                                a key made on a YubiKey, from its public half
                                (with tools/yubikey-sign open)
  keycheck                      has the keys a build would use sign something, and
                                says whether images trust them
  licences <image>              print docs/licences.md for that image
  sources <image>               the source of every package the image ships, one
                                archive each, with SOURCES.txt (out/<image>-sources)
  manual                        the user manual from docs/ (out/index.html; copy to docs/)
  upstream [<recipe>...]        compare recipes with Arch Linux, with the Arch
                                security tracker's advisories for each
  arch <recipe>                 print the Arch PKGBUILD the recipe follows
  hash <file>...                print sha256 and sha512 of files";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(e) = dispatch(&args) {
        eprintln!("tbuild: {e}");
        std::process::exit(1);
    }
}

fn dispatch(args: &[String]) -> R<()> {
    let paths = Paths::from_env();
    let (cmd, rest) = match args.split_first() {
        Some((c, r)) => (c.as_str(), r),
        None => {
            println!("{USAGE}");
            return Ok(());
        }
    };
    let names: Vec<String> = rest.iter().filter(|a| !a.starts_with("--")).cloned().collect();
    let flag = |f: &str| rest.iter().any(|a| a == f);
    match cmd {
        "list" => {
            for name in recipe::all_names(&paths)? {
                let r = recipe::load(&paths, &name)?;
                let built = build::read_manifest(&paths, &name)?
                    .and_then(|m| Some(format!("{}-{}", m.value("package", "version")?, m.value("package", "release")?)))
                    .map_or("not built".to_string(), |v| if v == r.full_version() { "built".into() } else { format!("built {v} (stale)") });
                println!("{:<20} {:<30} {:<20} {}", r.name, r.full_version(), built, r.summary);
            }
        }
        "order" => {
            for n in recipe::order(&paths, &names)? {
                println!("{n}");
            }
        }
        "fetch" => {
            let names = if names.iter().any(|n| n == "all") { recipe::all_names(&paths)? } else { names };
            for n in names {
                let r = recipe::load(&paths, &n)?;
                fetch::fetch(&paths, &r)?;
                println!("tbuild: {n}: sources ok");
            }
        }
        "build-one" => {
            let [name] = names.as_slice() else { return Err("build-one takes exactly one recipe".into()) };
            let opts = build::Options { force: flag("--force"), verify: flag("--verify"), tests: flag("--tests"), resume: flag("--resume") };
            build::build_one(&paths, name, &opts)?;
        }
        "deps" => {
            let [name] = names.as_slice() else { return Err("deps takes exactly one recipe".into()) };
            build::install_deps(&paths, name)?;
        }
        "image" => {
            let [name] = names.as_slice() else { return Err("image takes exactly one image name (image/<name>.ini)".into()) };
            let tamper: Vec<String> = rest.iter().filter_map(|a| a.strip_prefix("--tamper=")).flat_map(|a| a.split(',')).map(String::from).collect();
            image::build(&paths, name, &image::Options { tamper })?;
        }
        "update" => {
            let [name] = names.as_slice() else { return Err("update takes exactly one image name".into()) };
            let serial = rest.iter().find_map(|a| a.strip_prefix("--serial=")).map(|s| s.parse::<u64>().map_err(|_| format!("--serial: '{s}' isn't a number"))).transpose()?;
            updates::update(&paths, name, serial, flag("--broken"), flag("--new-loader"))?;
        }
        "manual" => manual::manual(&paths)?,
        "licences" => {
            let [name] = names.as_slice() else { return Err("licences takes exactly one image name".into()) };
            print!("{}", image::licences(&paths, name)?);
        }
        "sources" => {
            let [name] = names.as_slice() else { return Err("sources takes exactly one image name (image/<name>.ini)".into()) };
            sources::sources(&paths, name)?;
        }
        "keygen" => {
            let [name] = names.as_slice() else { return Err("keygen takes exactly one key name".into()) };
            match rest.iter().find_map(|a| a.strip_prefix("--public=")) {
                Some(pem) => signing::adopt(&paths, name, std::path::Path::new(pem), rest.iter().find_map(|a| a.strip_prefix("--slot=")))?,
                None => updates::keygen(&paths, name)?,
            }
        }
        "keycheck" => signing::keycheck(&paths, updates::DEFAULT_KEY)?,
        "upstream" => upstream::report(&paths, &names)?,
        "arch" => {
            let [name] = names.as_slice() else { return Err("arch takes exactly one recipe".into()) };
            print!("{}", upstream::pkgbuild(&recipe::load(&paths, name)?)?);
        }
        "hash" => {
            for f in &names {
                let p = std::path::Path::new(f);
                println!("{f}\n  sha256 = {}\n  sha512 = {}", util::sha256_file(p)?, util::sha512_file(p)?);
            }
        }
        "help" | "--help" | "-h" => println!("{USAGE}"),
        other => return Err(format!("unknown command '{other}'\n{USAGE}")),
    }
    Ok(())
}
