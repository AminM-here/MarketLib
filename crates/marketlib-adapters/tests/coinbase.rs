//! Runs the adapter against a local server that imitates the documented API.
#![cfg(feature = "coinbase")]

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use marketlib_adapters::coinbase::Coinbase;
use marketlib_core::{Adapter, Error, Instrument, Resolution, TimeRange, Timestamp};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

/// Trades 1..=COUNT, one per second starting at BASE.
const COUNT: u64 = 500_000;
const BASE: i64 = 1_700_000_000;

fn respond(path: &str, query: &HashMap<String, String>) -> (u16, String) {
    let number = |key: &str| query.get(key).and_then(|v| v.parse::<i64>().ok());
    if path == "/products/BTC-USD/trades" {
        let end = number("after").map_or(COUNT + 1, |a| a as u64).min(COUNT + 1);
        let rows: Vec<String> = (1..end)
            .rev()
            .take(number("limit").unwrap_or(1000) as usize)
            .map(|id| {
                let time = chrono::DateTime::from_timestamp(BASE + id as i64, 0)
                    .unwrap()
                    .to_rfc3339();
                format!(r#"{{"trade_id":{id},"time":"{time}","price":"100.50","size":"0.1","side":"buy"}}"#)
            })
            .collect();
        (200, format!("[{}]", rows.join(",")))
    } else if path == "/products/BTC-USD/candles" {
        let (start, end) = (number("start").unwrap(), number("end").unwrap());
        let step = number("granularity").unwrap();
        assert!((end - start) / step < 300, "too many candles requested");
        // Newest first, plus one candle before `start`, as Coinbase may return.
        let rows: Vec<String> = (-1..=(end - start) / step)
            .rev()
            .map(|i| format!("[{},99.5,101,100,100.5,1e-05]", start + i * step))
            .collect();
        (200, format!("[{}]", rows.join(",")))
    } else {
        (404, r#"{"message":"NotFound"}"#.into())
    }
}

/// Returns the base URL and the log of requests. The first `throttled` get 429.
async fn server(mut throttled: usize) -> (String, Arc<Mutex<Vec<String>>>) {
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
            let (path, query) = target.split_once('?').unwrap_or((&target, ""));
            let query = query.split('&').filter_map(|p| p.split_once('='));
            let query = query.map(|(k, v)| (k.into(), v.into())).collect();
            let (status, body) = if throttled > 0 {
                throttled -= 1;
                (429, String::new())
            } else {
                respond(path, &query)
            };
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

fn btc() -> Instrument {
    Instrument::new("BTC/USD").unwrap()
}

#[tokio::test]
async fn candles_are_split_into_requests_of_300() {
    let (url, log) = server(0).await;
    let coinbase = Coinbase::with_base_url(url, Duration::ZERO).unwrap();
    let start = 1_700_000_040;
    let bars = coinbase
        .fetch_bars(&btc(), Resolution::MINUTE, range(start, start + 700 * 60))
        .await
        .unwrap();
    assert_eq!(bars.len(), 700);
    assert!(bars
        .windows(2)
        .all(|w| w[1].time.0 - w[0].time.0 == Resolution::MINUTE.nanos()));
    assert_eq!(bars[0].volume.to_string(), "0.00001");
    assert_eq!(log.lock().unwrap().len(), 3);
}

#[tokio::test]
async fn old_trades_are_found_without_paging_through_everything() {
    let (url, log) = server(0).await;
    let coinbase = Coinbase::with_base_url(url, Duration::ZERO).unwrap();
    for (from, to) in [
        (1_000, 4_500),
        (4_500, 8_000),
        (250_000, 250_010),
        (499_990, 600_000),
        (0, 5),
    ] {
        let found = coinbase
            .fetch_trades(&btc(), range(BASE + from, BASE + to))
            .await
            .unwrap();
        let expected: Vec<u64> = (from.max(1)..to.min(COUNT as i64 + 1))
            .map(|i| i as u64)
            .collect();
        assert_eq!(
            found.iter().map(|t| t.id).collect::<Vec<_>>(),
            expected,
            "{from}..{to}"
        );
    }
    let requests = log.lock().unwrap().len();
    assert!(requests < 80, "{requests} requests");
}

#[tokio::test]
async fn retries_throttling_and_reports_unknown_products() {
    let (url, log) = server(1).await;
    let coinbase = Coinbase::with_base_url(url, Duration::ZERO).unwrap();
    coinbase
        .fetch_trades(&btc(), range(BASE + 499_000, BASE + 499_001))
        .await
        .unwrap();
    assert!(log.lock().unwrap().len() >= 2);
    let unknown = coinbase
        .fetch_trades(&Instrument::new("NOPE/USD").unwrap(), range(0, 1))
        .await;
    assert!(matches!(unknown, Err(Error::UnknownInstrument(_))));
}
