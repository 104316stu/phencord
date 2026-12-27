#[path = "../phencord-launcher/windows_resources.rs"]
mod windows_resources;

fn main() {
   println!("cargo:rerun-if-changed=../../assets/phencord.ico");
   if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
      windows_resources::embed_windows_resources("Phencord Setup", "PhencordInstaller.exe");
   }
}
