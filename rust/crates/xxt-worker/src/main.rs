//! Development entry of the task process (the shipped one is 学习通PLUS.exe, see lib.rs).
fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--version") {
        println!("{}", xxt_core::version());
        std::process::exit(0);
    }
    let code = xxt_worker::dispatch(&args).unwrap_or_else(|| {
        println!("用法: chaoxing-worker.exe --worker <config.ini> <data-directory>");
        2
    });
    std::process::exit(code);
}
