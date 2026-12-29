//! Runs the adapters against a local server that imitates the response shapes.
#![cfg(all(feature = "nobitex", feature = "wallex", feature = "bitpin"))]

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use marketlib_adapters::{bitpin::Bitpin, nobitex::Nobitex, wallex::Wallex};
use marketlib_core::{Adapter, Error, Instrument, Resolution, TimeRange, Timestamp};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

/// Answers each request whose target starts with a route. Returns URL and log.
async fn server(routes: &'static [(&'static str, &'static str)]) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let log = Arc::new(Mutex::new(Vec::new()));
    let seen = log.clone();
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buffer = vec![0; 4096];
            let read = socket.read(&mut buffer).await.unwrap();
            let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
            let target = request.split_whitespace().nth(1).unwrap_or("/").to_string();
            seen.lock().unwrap().push(target.clone());
            let found = routes.iter().find(|(route, _)| target.starts_with(route));
            let (status, body) = found.map_or((404, "{}"), |(_, body)| (200, *body));
            let reply = format!(
                "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(reply.as_bytes()).await.unwrap();
        }
    });
    (url, log)
}

fn range(a: i64, b: i64) -> TimeRange {
    TimeRange::new(Timestamp::from_secs(a), Timestamp::from_secs(b)).unwrap()
}

fn btc_irt() -> Instrument {
    Instrument::new("BTC/IRT").unwrap()
}

const CANDLES: &str =
    r#"{"s":"ok","t":[60,120],"o":[100,"101.5"],"h":[102,103],"l":[99,100],"c":[101,102],"v":["0.5",1e-05]}"#;

#[tokio::test]
async fn nobitex_returns_toman_for_candles_and_trades() {
    let (url, log) = server(&[
        ("/market/udf/history", CANDLES),
        (
            "/v2/trades/BTCIRT",
            r#"{"status":"ok","trades":[{"time":90000,"price":"1.02E+3","volume":"0.1","type":"buy"},
                {"time":10000,"price":"1000","volume":"0.2","type":"sell"}]}"#,
        ),
    ])
    .await;
    let nobitex = Nobitex::with_base_url(url, Duration::ZERO, Duration::ZERO).unwrap();
    let bars = nobitex
        .fetch_bars(&btc_irt(), Resolution::MINUTE, range(60, 180))
        .await
        .unwrap();
    assert_eq!(bars[1].open.to_string(), "101.5");
    let trades = nobitex.fetch_trades(&btc_irt(), range(60, 120)).await.unwrap();
    assert_eq!(trades.len(), 1);
    assert_eq!(trades[0].price.to_string(), "102");
    assert!(log.lock().unwrap()[0].contains("symbol=BTCIRT&resolution=1&from=60&to=120"));
}

#[tokio::test]
async fn partial_trade_history_is_refused() {
    let (url, _) = server(&[(
        "/v1/trades",
        r#"{"success":true,"result":{"latestTrades":[
            {"timestamp":"1970-01-01T00:02:00Z","price":"5","quantity":"1"},
            {"timestamp":"1970-01-01T00:01:00Z","price":"4","quantity":"1"}]}}"#,
    )])
    .await;
    let wallex = Wallex::with_base_url(url, Duration::ZERO).unwrap();
    for start in [0, 60] {
        let old = wallex.fetch_trades(&btc_irt(), range(start, 180)).await;
        assert!(matches!(old, Err(Error::Unavailable(_))), "start {start}");
    }
    assert_eq!(
        wallex
            .fetch_trades(&btc_irt(), range(61, 180))
            .await
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn wallex_uses_tmn_and_reports_unknown_symbols() {
    let (url, log) = server(&[
        ("/v1/udf/history?symbol=BTCTMN", CANDLES),
        ("/v1/udf/history", r#"{"s":"error","errmsg":"unknown symbol"}"#),
    ])
    .await;
    let wallex = Wallex::with_base_url(url, Duration::ZERO).unwrap();
    let bars = wallex
        .fetch_bars(&btc_irt(), Resolution::MINUTE, range(60, 180))
        .await
        .unwrap();
    assert_eq!(bars[1].volume.to_string(), "0.00001");
    let unknown = Instrument::new("NOPE/IRT").unwrap();
    let result = wallex
        .fetch_bars(&unknown, Resolution::MINUTE, range(60, 180))
        .await;
    assert!(matches!(result, Err(Error::UnknownInstrument(_))));
    assert!(log.lock().unwrap()[0].contains("symbol=BTCTMN"));
}

#[tokio::test]
async fn bitpin_reads_trades_with_fractional_seconds() {
    let (url, _) = server(&[(
        "/api/v1/mth/matches/BTC_IRT/",
        r#"[{"id":"b","time":100.25,"price":"7","base_amount":"0.3","side":"buy"},
            {"id":"a","time":50,"price":"6","base_amount":"0.1","side":"sell"}]"#,
    )])
    .await;
    let bitpin = Bitpin::with_base_url(url, Duration::ZERO).unwrap();
    let trades = bitpin.fetch_trades(&btc_irt(), range(60, 120)).await.unwrap();
    assert_eq!(trades.len(), 1);
    assert_eq!(trades[0].time.0, 100_250_000_000);
    let other = bitpin
        .fetch_trades(&Instrument::new("BTC/USD").unwrap(), range(60, 120))
        .await;
    assert!(matches!(other, Err(Error::UnknownInstrument(_))));
}

#[tokio::test]
async fn order_books_are_sorted_in_toman_and_cut_to_depth() {
    let (url, log) = server(&[
        (
            "/v3/orderbook/BTCIRT",
            r#"{"status":"ok","lastUpdate":"5000","bids":[["980","1"],["990","2"]],
                "asks":[["1010","3"],["1000","4"]]}"#,
        ),
        (
            "/v1/depth",
            r#"{"success":true,"result":{"bid":[{"price":"98","quantity":1e-06}],
                "ask":[{"price":"101","quantity":0.5}]}}"#,
        ),
        (
            "/api/v1/mth/orderbook/BTC_IRT/",
            r#"{"bids":[["98","1"]],"asks":[["101","2"]]}"#,
        ),
    ])
    .await;
    let nobitex = Nobitex::with_base_url(url.clone(), Duration::ZERO, Duration::ZERO).unwrap();
    let book = nobitex.order_book(&btc_irt(), 1).await.unwrap();
    assert_eq!((book.bids.len(), book.asks.len()), (1, 1));
    assert_eq!(book.bids[0].price.to_string(), "99");
    assert_eq!(book.asks[0].price.to_string(), "100");
    assert_eq!(book.time.0, 5_000_000_000);

    let wallex = Wallex::with_base_url(url.clone(), Duration::ZERO).unwrap();
    let book = wallex.order_book(&btc_irt(), 10).await.unwrap();
    assert_eq!(book.bids[0].quantity.to_string(), "0.000001");

    let bitpin = Bitpin::with_base_url(url, Duration::ZERO).unwrap();
    let book = bitpin.order_book(&btc_irt(), 10).await.unwrap();
    assert_eq!(book.asks[0].price.to_string(), "101");
    assert!(log.lock().unwrap()[1].contains("symbol=BTCTMN"));
}

#[tokio::test]
async fn a_swapped_order_book_is_refused() {
    let (url, _) = server(&[(
        "/api/v1/mth/orderbook/BTC_IRT/",
        r#"{"bids":[["101","1"]],"asks":[["98","2"]]}"#,
    )])
    .await;
    let bitpin = Bitpin::with_base_url(url, Duration::ZERO).unwrap();
    assert!(matches!(
        bitpin.order_book(&btc_irt(), 10).await,
        Err(Error::Provider(_))
    ));
}

#[tokio::test]
async fn bitpin_reads_candles_and_asks_for_book_depth() {
    let (url, log) = server(&[
        (
            "/api/v1/mkt/candles/",
            r#"[{"open":100,"close":110,"low":"90","high":"120","volume":"1.25","ts":60.0,
                "resolution":"1m","time":60000}]"#,
        ),
        (
            "/api/v1/mth/orderbook/BTC_IRT/",
            r#"{"bids":[["98","1"]],"asks":[["101","2"]]}"#,
        ),
    ])
    .await;
    let bitpin = Bitpin::with_base_url(url, Duration::ZERO).unwrap();
    let bars = bitpin
        .fetch_bars(&btc_irt(), Resolution::MINUTE, range(60, 180))
        .await
        .unwrap();
    assert_eq!(bars.len(), 1);
    assert_eq!(bars[0].high.to_string(), "120");
    bitpin.order_book(&btc_irt(), 200).await.unwrap();
    let log = log.lock().unwrap();
    assert!(log[0].contains("symbol=BTC_IRT&res=1m&from=60&to=180"));
    assert!(log[1].ends_with("?limit=50"));
}
