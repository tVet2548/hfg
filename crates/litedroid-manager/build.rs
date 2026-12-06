fn main() {
    let config = slint_build::CompilerConfiguration::new()
        .with_include_paths(vec![std::path::PathBuf::from("../../ui")]);
    slint_build::compile_with_config("../../ui/wizard.slint", config.clone())
        .expect("Failed to compile ui/wizard.slint");
    slint_build::compile_with_config("../../ui/manager.slint", config)
        .expect("Failed to compile ui/manager.slint");
}
