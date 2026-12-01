fn main() {
    println!("cargo::rustc-check-cfg=cfg(has_embed_cjk)");
    println!("cargo::rustc-check-cfg=cfg(has_embed_cjk_strong)");
    println!("cargo::rerun-if-changed=assets/vivoSans-Medium.ttf");
    println!("cargo::rerun-if-changed=assets/vivoSans-DemiBold.ttf");

    let text = std::path::Path::new("assets/vivoSans-Medium.ttf");
    if text.exists() {
        println!("cargo::rustc-cfg=has_embed_cjk");
    } else {
        println!(
            "cargo::warning=未找到 assets/vivoSans-Medium.ttf，退回系统字体（仍可运行）"
        );
    }

    let strong = std::path::Path::new("assets/vivoSans-DemiBold.ttf");
    if strong.exists() {
        println!("cargo::rustc-cfg=has_embed_cjk_strong");
    }
}
