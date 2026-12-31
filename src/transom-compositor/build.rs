fn main() {
    // The compositor's own windows (title bars, the secure prompt, the
    // switcher, the lock screen), in the Fluent style like the desktop.
    let config = slint_build::CompilerConfiguration::new().with_style("fluent".into());
    slint_build::compile_with_config("ui/compositor.slint", config).expect("Slint compile");
}
