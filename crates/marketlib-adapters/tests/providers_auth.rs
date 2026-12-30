//! Ramzinex, Aban Tether and token handling, against a local server.
#![cfg(all(
    feature = "abantether",
    feature = "bitpin",
    feature = "nobitex",
    feature = "ramzinex",
    feature = "wallex"
))]

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use marketlib_adapters::{
    abantether::AbanTether, bitpin::Bitpin, nobitex::Nobitex, ramzinex::Ramzinex, wallex::Wallex,
};
use marketlib_core::{Adapter, Error, Instrument, Resolution, TimeRange, Timestamp};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

type Log = Arc<Mutex<Vec<String>>>;

/// `reply` gets the whole request and how many came before it.
async fn server(reply: fn(&str, usize) -> (u16, &'static str)) -> (String, Log) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let log: Log = Default::default();
    let seen = log.clone();
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            let mut buffer = [0; 4096];
            // Read the headers and any body.
            loop {
                let read = socket.read(&mut buffer).await.unwrap();
                request.extend_from_slice(&buffer[..read]);
                let text = String::from_utf8_lossy(&request).to_lowercase();
                let Some(end) = text.find("\r\n\r\n") else {
                    continue;
                };
                let length = text
                    .lines()
                    .find_map(|l| l.strip_prefix("content-length: ")?.trim().parse::<usize>().ok())
                    .unwrap_or(0);
                if read == 0 || request.len() >= end + 4 + length {
                    break;
                }
            }
            let request = String::from_utf8_lossy(&request).into_owned();
            let count = seen.lock().unwrap().len();
            let (status, body) = reply(&request, count);
            seen.lock().unwrap().push(request);
            let response = format!(
                "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(response.as_bytes()).await.unwrap();
        }
    });
    (url, log)
}

fn range(a: i64, b: i64) -> TimeRange {
    TimeRange::new(Timestamp::from_secs(a), Timestamp::from_secs(b)).unwrap()
}

fn market(name: &str) -> Instrument {
    Instrument::new(name).unwrap()
}

const PAIRS: &str = r#"{"status":0,"data":{"pairs":[{"id":11,
    "base_currency":{"symbol":{"en":"usdt"}},"quote_currency":{"symbol":{"en":"irr"}},
    "trading_chart_settings":{"ramzinex":"usdtirr"}}]}}"#;

fn ramzinex(request: &str, _: usize) -> (u16, &'static str) {
    let target = request.split_whitespace().nth(1).unwrap_or("");
    let body = if target.ends_with("/pairs") {
        PAIRS
    } else if target.contains("buys_sells") {
        r#"{"status":0,"data":{"buys":[[990,1,990],[980,2,1960]],"sells":[[1010,1,1010],[1000,3,3000]]}}"#
    } else if target.ends_with("/trades") {
        r#"{"status":0,"data":[[1000,2.5,"x","buy",120,"b"],[900,1,"x","sell",30,"a"]]}"#
    } else {
        r#"{"s":"ok","t":[61,121],"o":[1000,1000],"h":[1100,1100],"l":[900,900],"c":[1050,1050],"v":[5,6]}"#
    };
    (200, body)
}

#[tokio::test]
async fn ramzinex_returns_toman_and_utc_candles() {
    let (url, log) = server(ramzinex).await;
    let adapter = Ramzinex::with_base_url(url.clone(), url, Duration::ZERO).unwrap();
    let usdt = market("USDT/IRT");
    let bars = adapter
        .fetch_bars(&usdt, Resolution::MINUTE, range(60, 180))
        .await
        .unwrap();
    assert_eq!(
        bars.iter().map(|b| b.time.0 / 1_000_000_000).collect::<Vec<_>>(),
        [60, 120]
    );
    assert_eq!(bars[0].open.to_string(), "100");
    let trades = adapter.fetch_trades(&usdt, range(60, 180)).await.unwrap();
    assert_eq!(
        (trades.len(), trades[0].price.to_string()),
        (1, "100".to_string())
    );
    let book = adapter.order_book(&usdt, 1).await.unwrap();
    assert_eq!(
        (book.bids[0].price.to_string(), book.asks[0].price.to_string()),
        ("99".into(), "100".into())
    );
    let unknown = adapter.order_book(&market("NOPE/IRT"), 1).await;
    assert!(matches!(unknown, Err(Error::UnknownInstrument(_))));
    assert!(log.lock().unwrap()[1].contains("symbol=usdtirr&resolution=1&"));
}

#[tokio::test]
async fn abantether_reads_hourly_usdt_without_volume() {
    let (url, _) = server(|_, _| (200, r#"{"s":"ok","t":[3600],"o":[5],"h":[6],"l":[4],"c":[5]}"#)).await;
    let adapter = AbanTether::with_base_url(url, Duration::ZERO).unwrap();
    let bars = adapter
        .fetch_bars(&market("USDT/IRT"), Resolution::HOUR, range(3600, 7200))
        .await
        .unwrap();
    assert_eq!(
        (bars[0].close.to_string(), bars[0].volume.to_string()),
        ("5".into(), "0".into())
    );
    let other = adapter
        .fetch_bars(&market("BTC/IRT"), Resolution::HOUR, range(3600, 7200))
        .await;
    assert!(matches!(other, Err(Error::UnknownInstrument(_))));
}

const BOOK: &str = r#"{"bids":[["98","1"]],"asks":[["101","2"]]}"#;

#[tokio::test]
async fn each_provider_gets_its_own_header() {
    let (url, log) = server(|request, _| {
        if request.contains("/v1/depth") {
            (200, r#"{"result":{"bid":[],"ask":[]}}"#)
        } else if request.contains("/v3/orderbook") {
            (200, r#"{"lastUpdate":1,"bids":[],"asks":[]}"#)
        } else {
            (200, r#"{"s":"no_data"}"#)
        }
    })
    .await;
    let btc = market("BTC/IRT");
    let nobitex = Nobitex::with_base_url(url.clone(), Duration::ZERO, Duration::ZERO).unwrap();
    nobitex
        .with_token("n-secret")
        .unwrap()
        .order_book(&btc, 1)
        .await
        .unwrap();
    let wallex = Wallex::with_base_url(url.clone(), Duration::ZERO).unwrap();
    wallex
        .with_token("w-secret")
        .unwrap()
        .order_book(&btc, 1)
        .await
        .unwrap();
    let aban = AbanTether::with_base_url(url, Duration::ZERO)
        .unwrap()
        .with_token("a-secret")
        .unwrap();
    aban.fetch_bars(&market("USDT/IRT"), Resolution::HOUR, range(3600, 7200))
        .await
        .unwrap();
    let log = log.lock().unwrap();
    assert!(log[0].contains("authorization: Token n-secret"));
    assert!(log[1].contains("x-api-key: w-secret"));
    assert!(log[2].contains("authorization: a-secret"));
}

#[tokio::test]
async fn bitpin_logs_in_and_renews_an_expired_token() {
    let (url, log) = server(|request, count| {
        if request.starts_with("POST /api/v1/usr/authenticate/") {
            (
                200,
                if count == 0 {
                    r#"{"access":"first"}"#
                } else {
                    r#"{"access":"second"}"#
                },
            )
        } else if request.contains("Bearer first") && count > 1 {
            (401, r#"{"detail":"expired first"}"#)
        } else {
            (200, BOOK)
        }
    })
    .await;
    let adapter = Bitpin::with_base_url(url, Duration::ZERO)
        .unwrap()
        .with_credentials("k", "s")
        .unwrap();
    adapter.order_book(&market("BTC/IRT"), 1).await.unwrap();
    adapter.order_book(&market("BTC/IRT"), 1).await.unwrap();
    let log = log.lock().unwrap();
    assert_eq!(log.iter().filter(|r| r.starts_with("POST")).count(), 2);
    assert!(log[0].contains(r#""secret_key":"s""#));
    assert!(log.last().unwrap().contains("Bearer second"));
}

#[tokio::test]
async fn tokens_stay_out_of_errors_and_off_plain_http() {
    let (url, _) = server(|_, _| (401, r#"{"detail":"bad token w-secret"}"#)).await;
    let wallex = Wallex::with_base_url(url, Duration::ZERO)
        .unwrap()
        .with_token("w-secret")
        .unwrap();
    let error = wallex.order_book(&market("BTC/IRT"), 1).await.unwrap_err();
    assert!(error.to_string().contains("rejected the credentials"));
    assert!(!error.to_string().contains("w-secret"));

    let plain = Wallex::with_base_url("http://example.com", Duration::ZERO).unwrap();
    assert!(plain.with_token("w-secret").is_err());
    for bad in ["", "  ", "a\nb"] {
        assert!(Wallex::new().unwrap().with_token(bad).is_err(), "{bad:?}");
    }
}
