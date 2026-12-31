fn main() {
    // Every window's .slint file is reached from app.slint, so one compile
    // covers the whole program. The Fluent style is Windows 11's look.
    let config = slint_build::CompilerConfiguration::new().with_style("fluent".into());
    slint_build::compile_with_config("ui/app.slint", config).expect("Slint compile");
}
