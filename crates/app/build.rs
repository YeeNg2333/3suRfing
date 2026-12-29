fn main() {
    println!("cargo:rerun-if-changed=../../assets/windows/app.rc");
    println!("cargo:rerun-if-changed=../../assets/yeeng.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile(
            "../../assets/windows/app.rc",
            embed_resource::ParamsIncludeDirs(["../../assets"]),
        )
        .manifest_required()
        .expect("failed to embed Windows icon resource");
    }
}
