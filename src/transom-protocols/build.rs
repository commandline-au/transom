fn main() {
    // The protocol code is generated from the XML by a macro, which cargo
    // can't see: rebuild when the XML changes.
    println!("cargo:rerun-if-changed=protocols/transom-shell-v1.xml");
    println!("cargo:rerun-if-changed=protocols/transom-capture-v1.xml");
}
