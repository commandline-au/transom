//! transom-uaccess: run by udev for each device it tags `uaccess` as the
//! device appears (73-transom-uaccess.rules). If a desktop session runs on
//! the console, its user may use the device (see transom_config::seat).

fn main() {
    let Some(node) = std::env::args().nth(1) else {
        eprintln!("usage: transom-uaccess /dev/NODE");
        std::process::exit(2);
    };
    if let Some(uid) = transom_config::seat::seat_user() {
        if let Err(e) = transom_config::seat::set_access(std::path::Path::new(&node), uid, true) {
            eprintln!("transom-uaccess: {node}: {e}");
            std::process::exit(1);
        }
    }
}
