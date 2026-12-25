//! Embeds Flacora's icon and third-party notices in the Windows executable.
//! The window and taskbar icon is set at runtime through `cpui::Options::icon`.

const NOTICES: [(&str, &str); 4] = [
    ("CPUI_LICENSE", "assets/licenses/CPUI-LICENSE.txt"),
    ("CPUI_NOTICE", "assets/licenses/CPUI-NOTICE.txt"),
    ("FIGTREE_LICENSE", "assets/licenses/Figtree-OFL.txt"),
    ("LUCIDE_LICENSE", "assets/licenses/Lucide-LICENSE.txt"),
];

fn main() {
    println!("cargo:rerun-if-changed=assets/appicon.ico");
    for (_, path) in NOTICES {
        println!("cargo:rerun-if-changed={path}");
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("assets/appicon.ico");
        let notices: String = NOTICES.iter().map(|(name, path)| format!("{name} RCDATA \"{path}\"\n")).collect();
        resource.append_rc_content(&notices);
        if let Err(error) = resource.compile() {
            println!("cargo:warning=Windows executable resources not embedded: {error}");
        }
    }
}
