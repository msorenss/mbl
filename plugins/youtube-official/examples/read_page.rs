//! Reads a saved YouTube page and prints what the plugin would list:
//! `cargo run --example read_page -- page.html "Show title" [season]`
use mbl_plugin_youtube_official::parse::{self, Trust};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let html = std::fs::read_to_string(&args[1]).expect("page");
    let names = vec![args[2].clone()];
    let season = args.get(3).and_then(|s| s.parse().ok());
    let data = parse::initial_data(&html).expect("ytInitialData");
    let trust = Trust { verified: true, extra: vec![] };
    let videos = parse::videos(&data);
    println!("videos {} playlists {}", videos.len(), parse::playlists(&data).len());
    for p in parse::playlists(&data) {
        println!("playlist {} {:?} trusted={}", p.id, p.title, trust.allows(&p));
    }
    let owner = parse::playlist_owner(&data);
    for e in parse::episodes(&videos, &names, season, |v| {
        trust.allows(v) || owner.as_deref() == Some(v.channel_id.as_str())
    }) {
        println!("{} {} {}", e["episode"], e["url"], e["title"]);
    }
}
