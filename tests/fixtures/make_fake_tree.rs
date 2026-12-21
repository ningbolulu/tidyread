//! 生成仅用于测试的资料树。
//! 运行方式：rustc tests/fixtures/make_fake_tree.rs -o /tmp/make_fake_tree && /tmp/make_fake_tree PATH
use std::env;
use std::fs;
use std::io;
use std::path::PathBuf;

fn main() -> io::Result<()> {
    let root = env::args().nth(1).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("fake-tree"));
    fs::create_dir_all(root.join("notes"))?;
    fs::create_dir_all(root.join("protected.git"))?;
    fs::write(root.join("notes/readme.md"), "假资料，仅用于测试摘要和扫描。\n")?;
    fs::write(root.join("notes/duplicate-copy.txt"), "另一份假资料。\n")?;
    fs::write(root.join("protected.git/config"), "假仓库文件，不应搬动。\n")?;
    fs::write(root.join("control-char.txt"), b"text\x01with control char\n")?;
    println!("{}", root.display());
    Ok(())
}
