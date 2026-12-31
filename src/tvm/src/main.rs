//! tvm: boots Transom builds in QEMU and checks them, following a test script
//! in Transom INI format (see docs/testing.md). Runs inside the build container
//! with /dev/kvm passed through; use tools/tb test.

mod qmp;

use qmp::Qmp;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use transom_ini::{Document, Entry};

type R<T> = Result<T, String>;

const USAGE: &str = "\
usage: tvm run <test.ini | folder>...   run tests; a folder runs every .ini in it
       tvm --help";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.split_first() {
        Some((cmd, files)) if cmd == "run" && !files.is_empty() => run_all(files),
        _ => {
            println!("{USAGE}");
            0
        }
    };
    std::process::exit(code);
}

fn run_all(args: &[String]) -> i32 {
    let mut files = Vec::new();
    for a in args {
        let p = PathBuf::from(a);
        if p.is_dir() {
            let mut inis: Vec<PathBuf> = fs::read_dir(&p).map(|d| d.filter_map(|e| e.ok().map(|e| e.path())).filter(|f| f.extension().is_some_and(|x| x == "ini")).collect()).unwrap_or_default();
            inis.sort();
            files.extend(inis);
        } else {
            files.push(p);
        }
    }
    let mut failed = 0;
    for f in &files {
        let name = f.file_stem().unwrap().to_string_lossy().into_owned();
        let started = Instant::now();
        match run_test(f, &name) {
            Ok(()) => println!("PASS {name} ({:.1}s)", started.elapsed().as_secs_f32()),
            Err(e) => {
                failed += 1;
                println!("FAIL {name} ({:.1}s): {e}", started.elapsed().as_secs_f32());
            }
        }
    }
    println!("{} passed, {failed} failed", files.len() - failed);
    i32::from(failed > 0)
}

fn expand(v: &str) -> String {
    let work = std::env::var("TRANSOM_WORK").unwrap_or_else(|_| "/work".into());
    let src = std::env::var("TRANSOM_SRC").unwrap_or_else(|_| "/src".into());
    v.replace("${work}", &work).replace("${src}", &src)
}

/// Serial output collected by a reader thread, with the position the last
/// `expect` matched at, so each expect only looks at newer output.
struct Console {
    text: Arc<Mutex<String>>,
    seen: usize,
}

struct Vm {
    child: Child,
    console: Console,
    qmp: Option<Qmp>,
    out_dir: PathBuf,
    timeout: Duration,
    fail_on: Vec<String>,
    /// The test has moved the pointer itself (see the pixel step).
    pointer_used: bool,
}

impl Drop for Vm {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn run_test(file: &Path, name: &str) -> R<()> {
    let doc = Document::load(file).map_err(|e| e.to_string())?;
    let vm = doc.section("vm").ok_or("needs a [vm] section")?;
    let steps = doc.section("steps").ok_or("needs a [steps] section")?;
    let work = PathBuf::from(expand("${work}"));
    let out_dir = work.join("tests").join(name);
    let _ = fs::remove_dir_all(&out_dir);
    fs::create_dir_all(&out_dir).map_err(|e| format!("creating {}: {e}", out_dir.display()))?;

    let out_str = out_dir.to_string_lossy().into_owned();
    let get = |k: &str| vm.value(k).map(|v| expand(v).replace("${out}", &out_str));
    let dur = |k: &str, d: u64| vm.get(k).map_or(Ok(Duration::from_secs(d)), |e| e.as_duration().map_err(|e| e.to_string()));
    let mut args: Vec<String> = Vec::new();
    let mut push = |a: &[&str]| args.extend(a.iter().map(|s| s.to_string()));

    let kvm = Path::new("/dev/kvm").exists();
    // Secure Boot firmware runs its variable store in SMM.
    let smm = if get("firmware").as_deref() == Some("uefi-secureboot") { ",smm=on" } else { "" };
    push(&["-machine", &format!("{}{smm},accel={}", get("machine").unwrap_or("q35".into()), if kvm { "kvm" } else { "tcg" })]);
    // qemu64 is close to the x86-64 v1 baseline, so tests catch builds that
    // accidentally need newer CPU instructions.
    push(&["-cpu", &get("cpu").unwrap_or("qemu64".into())]);
    push(&["-m", &format!("{}M", vm.get("memory").map_or(Ok(1 << 30), |e| e.as_size().map_err(|e| e.to_string()))? >> 20)]);
    push(&["-smp", &get("cpus").unwrap_or("2".into())]);
    push(&["-display", "none", "-monitor", "none", "-serial", "stdio"]);
    // A restart ends the test unless it may restart (reboot = yes: an
    // installed system restarting into an update, for example).
    if get("reboot").as_deref() != Some("yes") {
        push(&["-no-reboot"]);
    }
    // boot = once-cdrom: the first start is from the CD, later ones from the
    // disk (installing, then starting the installed system).
    match get("boot").as_deref() {
        None => {}
        Some("once-cdrom") => push(&["-boot", "once=d"]),
        // The CD before a disk that starts something itself (UEFI too).
        Some("cdrom-first") => {}
        Some(other) => return Err(format!("boot '{other}' unknown (once-cdrom, cdrom-first)")),
    }
    match get("display").as_deref().unwrap_or("std") {
        "none" => push(&["-vga", "none"]),
        "std" => push(&["-vga", "std"]),
        "virtio" => push(&["-device", "virtio-vga"]),
        // Two screens on one virtual GPU (multi-monitor tests).
        "virtio2" => push(&["-device", "virtio-vga,id=video0,max_outputs=2"]),
        "virtio-gl" => push(&["-device", "virtio-vga-gl"]),
        other => return Err(format!("display '{other}' unknown (none, std, virtio, virtio2, virtio-gl)")),
    }
    // With a screen, a tablet gives the pointer steps exact positions, and a
    // virtio keyboard takes the typing (through the emulated PS/2 keyboard
    // a key's release reached the guest only with the next input event, so
    // the last key typed repeated).
    if get("display").as_deref() != Some("none") {
        push(&["-device", "virtio-tablet-pci"]);
        push(&["-device", "virtio-keyboard-pci"]);
    }
    match get("firmware").as_deref().unwrap_or("bios") {
        "bios" => {}
        fw @ ("uefi" | "uefi-secureboot") => {
            let code = if fw == "uefi" { "OVMF_CODE.4m.fd" } else { "OVMF_CODE.secboot.4m.fd" };
            let vars = out_dir.join("OVMF_VARS.fd");
            if fw == "uefi" {
                fs::copy("/usr/share/edk2/x64/OVMF_VARS.4m.fd", &vars).map_err(|e| format!("copying UEFI variables: {e}"))?;
            } else {
                // A PC as sold: Microsoft's keys, Secure Boot on; `mok` lists
                // certificates already enrolled in shim's MokList.
                let mut c = Command::new("virt-fw-vars");
                c.args(["-i", "/usr/share/edk2/x64/OVMF_VARS.4m.fd", "-o"]).arg(&vars).args(["--enroll-microsoft", "--secure-boot"]);
                for m in get("mok").unwrap_or_default().split(',').map(str::trim).filter(|m| !m.is_empty()) {
                    c.args(["--add-mok", "605dab50-e046-4300-abb6-3dd810dd8b23", m]);
                }
                let out = c.output().map_err(|e| format!("virt-fw-vars: {e}"))?;
                if !out.status.success() {
                    return Err(format!("virt-fw-vars: {}", String::from_utf8_lossy(&out.stderr).trim()));
                }
                push(&["-global", "driver=cfi.pflash01,property=secure,value=on"]);
            }
            push(&["-drive", &format!("if=pflash,format=raw,readonly=on,file=/usr/share/edk2/x64/{code}")]);
            push(&["-drive", &format!("if=pflash,format=raw,file={}", vars.display())]);
        }
        other => return Err(format!("firmware '{other}' unknown (bios, uefi, uefi-secureboot)")),
    }
    if let Some(iso) = get("cdrom") {
        // id=cd0: a test can eject it (qmp eject {"device":"cd0","force":true}).
        if get("boot").as_deref() == Some("cdrom-first") {
            push(&["-drive", &format!("if=none,media=cdrom,readonly=on,id=cd0,file={iso}")]);
            push(&["-device", "ide-cd,drive=cd0,bootindex=0"]);
        } else {
            push(&["-drive", &format!("media=cdrom,readonly=on,id=cd0,file={iso}")]);
        }
    }
    // usb = IMAGE: the image written to a USB stick (an ISO raw, as image
    // writers do), first to start; usb_controller = ehci for a USB 2 PC
    // (the HP dv6), xhci by default. Writes go to a throwaway overlay.
    if let Some(img) = get("usb") {
        let overlay = out_dir.join("usb.qcow2");
        let status = Command::new("qemu-img").args(["create", "-q", "-f", "qcow2", "-F", "raw", "-b", &img]).arg(&overlay).status().map_err(|e| e.to_string())?;
        if !status.success() {
            return Err(format!("could not create overlay for {img}"));
        }
        match get("usb_controller").as_deref().unwrap_or("xhci") {
            "xhci" => push(&["-device", "qemu-xhci,id=usbc"]),
            "ehci" => push(&["-device", "usb-ehci,id=usbc"]),
            other => return Err(format!("usb_controller '{other}' unknown (xhci, ehci)")),
        }
        push(&["-drive", &format!("if=none,id=usb0,format=qcow2,cache=unsafe,file={}", overlay.display())]);
        push(&["-device", "usb-storage,bus=usbc.0,drive=usb0,removable=on,bootindex=0"]);
    }
    for (key, file) in [("disk", "disk.qcow2"), ("disk2", "disk2.qcow2"), ("disk3", "disk3.qcow2")] {
        let Some(disk) = get(key) else { continue };
        // Tests never change the original image: they write to a throwaway
        // overlay. blank:SIZE is a new empty disk (to install onto).
        let overlay = out_dir.join(file);
        let status = match disk.strip_prefix("blank:") {
            Some(size) => Command::new("qemu-img").args(["create", "-q", "-f", "qcow2"]).arg(&overlay).arg(size).status(),
            None => {
                let fmt = if disk.ends_with(".qcow2") { "qcow2" } else { "raw" };
                Command::new("qemu-img").args(["create", "-q", "-f", "qcow2", "-F", fmt, "-b", &disk]).arg(&overlay).status()
            }
        }
        .map_err(|e| e.to_string())?;
        if !status.success() {
            return Err(format!("could not create overlay for {disk}"));
        }
        // The overlay is thrown away after the test, so the guest's flushes
        // needn't wait for the host's disk (cache=unsafe): large copies in a
        // test otherwise crawl.
        // disk_bus = sata puts the disks on q35's own AHCI controller, as
        // VirtualBox does (the StepHub appliance); virtio otherwise.
        // disk_serial = TEXT (disk2_serial, disk3_serial): the serial number
        // the disk reports (drive approval knows disks by it; virtio disks
        // have none otherwise).
        let serial = get(&format!("{key}_serial")).map(|s| format!(",serial={s}")).unwrap_or_default();
        match get("disk_bus").as_deref().unwrap_or("virtio") {
            "virtio" if serial.is_empty() => push(&["-drive", &format!("if=virtio,format=qcow2,cache=unsafe,file={}", overlay.display())]),
            "virtio" => {
                push(&["-drive", &format!("if=none,id={key},format=qcow2,cache=unsafe,file={}", overlay.display())]);
                push(&["-device", &format!("virtio-blk-pci,drive={key}{serial}")]);
            }
            "sata" => {
                let port = match key { "disk" => 0, "disk2" => 1, _ => 2 };
                push(&["-drive", &format!("if=none,id={key},format=qcow2,cache=unsafe,file={}", overlay.display())]);
                push(&["-device", &format!("ide-hd,drive={key},bus=ide.{port}{serial}")]);
            }
            other => return Err(format!("disk_bus '{other}' unknown (virtio, sata)")),
        }
    }
    if let Some(k) = get("kernel") {
        push(&["-kernel", &k]);
        if let Some(i) = get("initrd") {
            push(&["-initrd", &i]);
        }
        push(&["-append", &get("append").unwrap_or("console=ttyS0".into())]);
    }
    match get("network").as_deref().unwrap_or("none") {
        "none" => push(&["-nic", "none"]),
        "user" => {
            // forward = tcp:2222:22, ... makes host port 2222 reach guest port 22.
            // nic_model = e1000 for the network card VirtualBox and the OVA use.
            let mut nic = format!("user,model={}", get("nic_model").unwrap_or("virtio-net-pci".into()));
            for f in get("forward").unwrap_or_default().split(',').map(str::trim).filter(|f| !f.is_empty()) {
                let parts: Vec<&str> = f.split(':').collect();
                let [proto @ ("tcp" | "udp"), host, guest] = parts.as_slice() else {
                    return Err(format!("forward '{f}' should be like tcp:2222:22"));
                };
                nic.push_str(&format!(",hostfwd={proto}::{host}-:{guest}"));
            }
            push(&["-nic", &nic]);
        }
        other => return Err(format!("network '{other}' unknown (none, user)")),
    }
    let qmp_sock = out_dir.join("qmp.sock");
    push(&["-qmp", &format!("unix:{},server=on,wait=off", qmp_sock.display())]);
    if let Some(extra) = get("qemu_args") {
        args.extend(extra.split_whitespace().map(String::from));
    }
    fs::write(out_dir.join("qemu-args.txt"), args.join("\n")).ok();

    let mut child = Command::new("qemu-system-x86_64")
        .args(&args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::from(fs::File::create(out_dir.join("qemu.log")).map_err(|e| e.to_string())?))
        .spawn()
        .map_err(|e| format!("starting QEMU: {e}"))?;

    let text = Arc::new(Mutex::new(String::new()));
    let mut stdout = child.stdout.take().unwrap();
    let (t2, log_path) = (text.clone(), out_dir.join("serial.log"));
    std::thread::spawn(move || {
        let mut log = fs::File::create(log_path).ok();
        let mut buf = [0u8; 4096];
        while let Ok(n) = stdout.read(&mut buf) {
            if n == 0 {
                break;
            }
            if let Some(l) = log.as_mut() {
                let _ = l.write_all(&buf[..n]);
            }
            t2.lock().unwrap().push_str(&String::from_utf8_lossy(&buf[..n]));
        }
    });

    let fail_on = vm.get("fail_on").map(Entry::as_list).unwrap_or_else(|| vec!["Kernel panic".into(), "BUG:".into(), "Oops:".into()]);
    let mut vm_state = Vm { child, console: Console { text, seen: 0 }, qmp: None, out_dir, timeout: dur("timeout", 60)?, fail_on, pointer_used: false };
    vm_state.qmp = Some(Qmp::connect(&qmp_sock, Duration::from_secs(60))?);

    for step in steps.entries() {
        if let Err(e) = run_step(&mut vm_state, step) {
            // What was on the screen when it failed (none if the VM has ended).
            let shot = vm_state.out_dir.join("failed.png");
            let seen = vm_state.qmp.as_mut().is_some_and(|q| q.screenshot_head(&shot, None).is_ok());
            let screen = if seen { format!("\n  screen: {}", shot.display()) } else { String::new() };
            return Err(format!("step {} ({}): {e}\n  serial log: {}{screen}", step.key, step.value, vm_state.out_dir.join("serial.log").display()));
        }
    }
    Ok(())
}

/// \n \r \t \e (escape) and \xHH (any byte below 0x80: \x05 is Ctrl-E).
fn unescape(s: &str) -> String {
    let s = s.replace("\\n", "\n").replace("\\r", "\r").replace("\\t", "\t").replace("\\e", "\x1b");
    let mut out = String::new();
    let mut rest = s.as_str();
    while let Some(i) = rest.find("\\x") {
        out.push_str(&rest[..i]);
        let hex = rest.get(i + 2..i + 4).and_then(|h| u8::from_str_radix(h, 16).ok()).filter(|b| *b < 0x80);
        match hex {
            Some(b) => {
                out.push(b as char);
                rest = &rest[i + 4..];
            }
            None => {
                out.push_str("\\x");
                rest = &rest[i + 2..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn run_step(vm: &mut Vm, step: &Entry) -> R<()> {
    let (cmd, arg) = step.value.split_once(' ').map_or((step.value.as_str(), ""), |(c, a)| (c, a.trim()));
    match cmd {
        "expect" => expect(vm, arg),
        "send" => {
            let stdin = vm.child.stdin.as_mut().ok_or("no serial input")?;
            stdin.write_all(unescape(arg).as_bytes()).and_then(|_| stdin.flush()).map_err(|e| e.to_string())
        }
        "type" => vm.qmp.as_mut().unwrap().type_text(&unescape(arg)),
        "key" => vm.qmp.as_mut().unwrap().send_key(arg),
        "screenshot" => {
            // `screenshot NAME` or `screenshot NAME HEAD` (a second screen: 1).
            let (name, head) = arg.split_once(' ').map_or((arg, None), |(n, h)| (n, h.trim().parse::<u32>().ok()));
            let file = vm.out_dir.join(format!("{name}.png"));
            vm.qmp.as_mut().unwrap().screenshot_head(&file, head)
        }
        "wait" => {
            let d = Entry { key: "wait".into(), value: arg.into(), file: step.file.clone(), line: step.line }.as_duration().map_err(|e| e.to_string())?;
            std::thread::sleep(d);
            // A failure shown meanwhile (a kernel panic) fails the test here.
            check_failures(vm)
        }
        "poweroff" => {
            // The guest should switch itself off before the timeout.
            let deadline = Instant::now() + vm.timeout;
            while Instant::now() < deadline {
                if let Some(status) = vm.child.try_wait().map_err(|e| e.to_string())? {
                    let _ = status;
                    return check_failures(vm);
                }
                std::thread::sleep(Duration::from_millis(200));
            }
            Err(format!("the VM was still running after {:?}", vm.timeout))
        }
        "quit" => vm.qmp.as_mut().unwrap().quit(),
        "run" | "run_fails" => {
            let command = expand(arg).replace("${out}", &vm.out_dir.to_string_lossy());
            host_command(vm, &command, cmd == "run")
        }
        "qmp" => {
            // ${out} and ${work} expand, so a step can name a file in the
            // test's results (a screendump of a second display device).
            let arg = expand(arg).replace("${out}", &vm.out_dir.to_string_lossy());
            let (command, json) = arg.split_once(' ').unwrap_or((arg.as_str(), "{}"));
            let args: serde_json::Value = serde_json::from_str(json).map_err(|e| format!("qmp arguments are not JSON: {e}"))?;
            vm.qmp.as_mut().unwrap().execute(command, args).map(|_| ())
        }
        "pixel" => {
            // The desktop starts with the pointer in the middle of the
            // screen, where many tests look at a window's pixels: a test that
            // hasn't placed the pointer itself has it parked in the top left
            // corner first (where it used to start).
            if !vm.pointer_used {
                // (QEMU's tablet starts at 0,0 and sends nothing for a move
                // to where it already is.)
                pointer(vm, "move", "1 1")?;
                pointer(vm, "move", "0 0")?;
                std::thread::sleep(Duration::from_millis(300));
            }
            pixel(vm, arg)
        }
        "move" | "click" | "tap" | "rclick" | "mclick" | "dclick" | "drag" | "scroll" => {
            vm.pointer_used = true;
            pointer(vm, cmd, arg)
        }
        "touch" | "longtouch" | "touchdrag" | "touchscroll" | "touchpinch" => touch(vm, cmd, arg),
        other => Err(format!("unknown step '{other}' (expect, send, type, key, screenshot, wait, poweroff, quit, run, run_fails, qmp, pixel, move, click, tap, rclick, mclick, dclick, drag, scroll, touch, longtouch, touchdrag, touchscroll, touchpinch)")),
    }
}

/// Touchscreen steps (R15), in screen pixels, through a virtio multitouch
/// screen (`-device virtio-multitouch-pci` in qemu_args): `touch X Y` (a
/// tap), `longtouch X Y` (held a second), `touchdrag X1 Y1 X2 Y2` (one
/// finger, in 10 steps), `touchscroll X Y DY` (two fingers 40 px apart
/// moved DY down, in 10 steps; negative is up), `touchpinch X Y D1 D2`
/// (R16: two fingers either side of X Y, D1 apart, moved apart or together
/// to D2, in 10 steps: spreading zooms in).
fn touch(vm: &mut Vm, cmd: &str, arg: &str) -> R<()> {
    let n: Vec<i64> = arg.split_whitespace().map(|v| v.parse::<i64>().map_err(|_| format!("'{v}' is not a number"))).collect::<Result<_, _>>()?;
    let want = match cmd {
        "touchdrag" => 4,
        "touchscroll" => 3,
        "touchpinch" => 4,
        _ => 2,
    };
    if n.len() != want {
        return Err(format!("{cmd} needs {want} numbers, not '{arg}'"));
    }
    let scratch = vm.out_dir.join("pointer.ppm");
    let qmp = vm.qmp.as_mut().unwrap();
    let (w, h, _) = qmp.screen(&scratch)?;
    let at = |x: i64, y: i64| (x.max(0) as usize, y.max(0) as usize);
    let step = || std::thread::sleep(Duration::from_millis(40));
    match cmd {
        "touch" | "longtouch" => {
            let (x, y) = at(n[0], n[1]);
            qmp.touch(0, "begin", x, y, w, h)?;
            std::thread::sleep(Duration::from_millis(if cmd == "touch" { 80 } else { 1200 }));
            qmp.touch(0, "end", x, y, w, h)?;
        }
        "touchdrag" => {
            let (x, y) = at(n[0], n[1]);
            qmp.touch(0, "begin", x, y, w, h)?;
            step();
            for i in 1..=10 {
                let (x, y) = at(n[0] + (n[2] - n[0]) * i / 10, n[1] + (n[3] - n[1]) * i / 10);
                qmp.touch(0, "update", x, y, w, h)?;
                step();
            }
            let (x, y) = at(n[2], n[3]);
            qmp.touch(0, "end", x, y, w, h)?;
        }
        "touchpinch" => {
            let (x0, y0) = (n[0], n[1].max(0) as usize);
            let half = |d: i64| (d / 2).max(1);
            let (a, b) = |d: i64| -> (usize, usize) { ((x0 - half(d)).max(0) as usize, (x0 + half(d)) as usize) }(n[2]);
            qmp.touch(0, "begin", a, y0, w, h)?;
            qmp.touch(1, "begin", b, y0, w, h)?;
            step();
            for i in 1..=10 {
                let d = n[2] + (n[3] - n[2]) * i / 10;
                let (a, b) = ((x0 - half(d)).max(0) as usize, (x0 + half(d)) as usize);
                qmp.touch(0, "update", a, y0, w, h)?;
                qmp.touch(1, "update", b, y0, w, h)?;
                step();
            }
            let (a, b) = ((x0 - half(n[3])).max(0) as usize, (x0 + half(n[3])) as usize);
            qmp.touch(0, "end", a, y0, w, h)?;
            qmp.touch(1, "end", b, y0, w, h)?;
        }
        _ => {
            let (x0, y0) = (n[0], n[1]);
            qmp.touch(0, "begin", (x0 - 20).max(0) as usize, y0.max(0) as usize, w, h)?;
            qmp.touch(1, "begin", (x0 + 20) as usize, y0.max(0) as usize, w, h)?;
            step();
            for i in 1..=10 {
                let y = (y0 + n[2] * i / 10).max(0) as usize;
                qmp.touch(0, "update", (x0 - 20).max(0) as usize, y, w, h)?;
                qmp.touch(1, "update", (x0 + 20) as usize, y, w, h)?;
                step();
            }
            let y = (y0 + n[2]).max(0) as usize;
            qmp.touch(0, "end", (x0 - 20).max(0) as usize, y, w, h)?;
            qmp.touch(1, "end", (x0 + 20) as usize, y, w, h)?;
        }
    }
    std::thread::sleep(Duration::from_millis(100));
    Ok(())
}

/// Pointer steps, in screen pixels: `move X Y`, `click X Y`, `tap X Y` (pressed and
/// released at once, as a touchpad tap), `rclick X Y`
/// (right button), `mclick X Y` (middle button), `dclick X Y` (double
/// click), `drag X1 Y1 X2 Y2 [STEPS]` (left button held, moved in STEPS
/// steps, 10 by default), `scroll X Y N` (N wheel notches, negative is up).
fn pointer(vm: &mut Vm, cmd: &str, arg: &str) -> R<()> {
    let n: Vec<i64> = arg.split_whitespace().map(|v| v.parse::<i64>().map_err(|_| format!("'{v}' is not a number"))).collect::<Result<_, _>>()?;
    let want = match cmd {
        "drag" => 4,
        "scroll" => 3,
        _ => 2,
    };
    let steps = if cmd == "drag" && n.len() == 5 { n[4].clamp(1, 200) } else { 10 };
    if n.len() != want && !(cmd == "drag" && n.len() == 5) {
        return Err(format!("{cmd} needs {want} numbers, not '{arg}'"));
    }
    let scratch = vm.out_dir.join("pointer.ppm");
    let qmp = vm.qmp.as_mut().unwrap();
    let (w, h, _) = qmp.screen(&scratch)?;
    let pause = || std::thread::sleep(Duration::from_millis(60));
    qmp.pointer_to(n[0].max(0) as usize, n[1].max(0) as usize, w, h)?;
    pause();
    match cmd {
        "click" | "rclick" | "mclick" => {
            let b = match cmd {
                "click" => "left",
                "rclick" => "right",
                _ => "middle",
            };
            qmp.button(b, true)?;
            pause();
            qmp.button(b, false)?;
        }
        // A touchpad tap: press and release together, as libinput sends a
        // light tap (a held click hid qupid's Run button not working).
        "tap" => {
            qmp.button("left", true)?;
            qmp.button("left", false)?;
        }
        "dclick" => {
            for _ in 0..2 {
                qmp.button("left", true)?;
                std::thread::sleep(Duration::from_millis(40));
                qmp.button("left", false)?;
                std::thread::sleep(Duration::from_millis(80));
            }
        }
        "drag" => {
            qmp.button("left", true)?;
            pause();
            // In steps, so the program sees the movement.
            for i in 1..=steps {
                let x = n[0] + (n[2] - n[0]) * i / steps;
                let y = n[1] + (n[3] - n[1]) * i / steps;
                qmp.pointer_to(x.max(0) as usize, y.max(0) as usize, w, h)?;
                pause();
            }
            qmp.button("left", false)?;
        }
        "scroll" => {
            let b = if n[2] < 0 { "wheel-up" } else { "wheel-down" };
            for _ in 0..n[2].unsigned_abs() {
                qmp.button(b, true)?;
                qmp.button(b, false)?;
                pause();
            }
        }
        _ => {}
    }
    pause();
    Ok(())
}

/// `pixel X Y #rrggbb`: waits until the screen pixel at X,Y has that colour
/// (each channel within 12 of it), for example to see that a window appeared.
fn pixel(vm: &mut Vm, arg: &str) -> R<()> {
    let parts: Vec<&str> = arg.split_whitespace().collect();
    let [x, y, colour] = parts.as_slice() else { return Err(format!("pixel needs X Y #rrggbb, not '{arg}'")) };
    let (x, y): (usize, usize) = (x.parse().map_err(|_| "bad X")?, y.parse().map_err(|_| "bad Y")?);
    // `!#rrggbb`: waits until the pixel is anything but that colour.
    let not = colour.starts_with('!');
    let hex = colour.trim_start_matches('!').trim_start_matches('#');
    let want: Vec<u8> = (0..3).map(|i| u8::from_str_radix(hex.get(i * 2..i * 2 + 2).unwrap_or("zz"), 16)).collect::<Result<_, _>>().map_err(|_| format!("'{colour}' is not #rrggbb"))?;
    let scratch = vm.out_dir.join("pixel.ppm");
    let deadline = Instant::now() + vm.timeout;
    let mut last = String::new();
    while Instant::now() < deadline {
        let (w, h, px) = vm.qmp.as_mut().unwrap().screen(&scratch)?;
        if x >= w || y >= h {
            return Err(format!("pixel {x},{y} is outside the {w}x{h} screen"));
        }
        let got = &px[(y * w + x) * 3..(y * w + x) * 3 + 3];
        if got.iter().zip(&want).all(|(g, w)| g.abs_diff(*w) <= 12) != not {
            return Ok(());
        }
        last = format!("#{:02x}{:02x}{:02x}", got[0], got[1], got[2]);
        std::thread::sleep(Duration::from_millis(500));
    }
    let wanted = if not { format!("anything but {}", &colour[1..]) } else { colour.to_string() };
    Err(format!("pixel {x},{y} was {last}, not {wanted}, after {:?}", vm.timeout))
}

/// Runs a shell command on the test host (in the build container), for
/// example ssh to a forwarded port. `run` needs it to succeed, `run_fails`
/// to fail; either way its output goes to host.log next to the serial log.
fn host_command(vm: &Vm, command: &str, want_success: bool) -> R<()> {
    let secs = vm.timeout.as_secs().max(1).to_string();
    let out = std::process::Command::new("timeout").args([secs.as_str(), "bash", "-c", command]).output().map_err(|e| format!("running '{command}': {e}"))?;
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(vm.out_dir.join("host.log")) {
        let _ = writeln!(f, "$ {command}\n{text}[exit {}]", out.status.code().unwrap_or(-1));
    }
    match (out.status.success(), want_success) {
        (true, true) | (false, false) => Ok(()),
        (false, true) => Err(format!("host command failed: {command}\n{}", text.trim_end())),
        (true, false) => Err(format!("host command succeeded but should have failed: {command}\n{}", text.trim_end())),
    }
}

fn check_failures(vm: &Vm) -> R<()> {
    let text = vm.console.text.lock().unwrap();
    for bad in &vm.fail_on {
        if let Some(pos) = text.find(bad.as_str()) {
            let line = text[pos..].lines().next().unwrap_or("");
            return Err(format!("serial output shows a failure: {line}"));
        }
    }
    Ok(())
}

fn expect(vm: &mut Vm, want: &str) -> R<()> {
    let deadline = Instant::now() + vm.timeout;
    loop {
        {
            let text = vm.console.text.lock().unwrap();
            if let Some(pos) = text[vm.console.seen..].find(want) {
                vm.console.seen += pos + want.len();
                drop(text);
                return check_failures(vm);
            }
        }
        check_failures(vm)?;
        if let Some(status) = vm.child.try_wait().map_err(|e| e.to_string())? {
            return Err(format!("QEMU exited ({status}) before '{want}' appeared"));
        }
        if Instant::now() > deadline {
            return Err(format!("'{want}' did not appear within {:?}", vm.timeout));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn unescape() {
        assert_eq!(super::unescape(r"a\nb\e[B\x05\x18 \xZZ \x9f"), "a\nb\x1b[B\x05\x18 \\xZZ \\x9f");
    }
}
