//! The mock 学习通 as a program (desktop end-to-end checks): prints `PORT <n>`, runs until
//! stdin closes. Point the worker at it with XXTPLUS_TEST_ORIGIN=http://127.0.0.1:<n>.

#[path = "../tests/common/mock.rs"]
mod mock;

fn main() {
    let (m, port) = mock::start();
    println!("PORT {port}");
    let mut s = String::new();
    while std::io::stdin().read_line(&mut s).map(|n| n > 0).unwrap_or(false) {
        s.clear();
    }
    eprintln!("reports: {}", m.reports.lock().len());
    for h in m.hits.lock().iter() {
        eprintln!("hit {h}");
    }
}
