//! Scores a play as the server would: `score CHART.txt PLAY.json`. The
//! server's tests use it where there is no WebAssembly build.

fn main() {
    let mut args = std::env::args().skip(1);
    let mut read = || std::fs::read(args.next().expect("score CHART PLAY")).expect("file");
    let (chart, play) = (read(), read());
    match stepcraft_online::score_json(&chart, &play) {
        Ok(json) => println!("{json}"),
        Err(e) => println!("{{\"error\":\"{e}\"}}"),
    }
}
