use meta_ui::compile_template;
use std::env;
use std::fs;
use std::path::Path;

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() != 3 {
        eprintln!("usage: {} <ui-source.json> <ui-template.json>", args[0]);
        std::process::exit(2);
    }
    let text = fs::read_to_string(&args[1]).unwrap_or_else(|e| {
        eprintln!("read {}: {e}", args[1]);
        std::process::exit(1);
    });
    let source: serde_json::Value = serde_json::from_str(&text).unwrap_or_else(|e| {
        eprintln!("parse {}: {e}", args[1]);
        std::process::exit(1);
    });
    let compiled = compile_template(&source).unwrap_or_else(|e| {
        eprintln!("compile: {e}");
        std::process::exit(1);
    });
    let pretty = serde_json::to_string_pretty(&compiled).unwrap();
    let out = Path::new(&args[2]);
    if let Some(parent) = out.parent() {
        let _ = fs::create_dir_all(parent);
    }
    fs::write(out, format!("{pretty}\n")).unwrap_or_else(|e| {
        eprintln!("write {}: {e}", out.display());
        std::process::exit(1);
    });
    println!("compiled {} -> {}", args[1], args[2]);
}
