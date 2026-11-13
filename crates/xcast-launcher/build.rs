fn main() {
    #[cfg(target_os = "windows")]
    {
        println!("cargo:rerun-if-changed=../../packaging/windows/xcast.rc");
        println!("cargo:rerun-if-changed=../../packaging/windows/AppIcon.ico");
        embed_resource::compile("../../packaging/windows/xcast.rc", embed_resource::NONE)
            .manifest_required()
            .expect("compile XCast application icon");
    }
}
