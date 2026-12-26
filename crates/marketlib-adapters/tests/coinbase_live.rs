#![cfg(feature = "coinbase")]

use futures::{SinkExt, StreamExt};
use marketlib_adapters::coinbase::Coinbase;
use marketlib_core::{Adapter, Channel, Error, EventData, Gap, Instrument};
use tokio::net::TcpListener;
use tokio_tungstenite::{accept_async, tungstenite::Message};

async fn feed_server(replies: &'static [&'static str]) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let (socket, _) = listener.accept().await.unwrap();
        let mut socket = accept_async(socket).await.unwrap();
        let request = socket.next().await.unwrap().unwrap().into_text().unwrap();
        assert!(request.contains("BTC-USD") && request.contains("level2_batch"));
        for reply in replies {
            socket.send(Message::text(*reply)).await.unwrap();
        }
        socket.close(None).await.ok();
        while socket.next().await.is_some() {}
    });
    url
}

fn coinbase(url: String) -> Coinbase {
    Coinbase::new().unwrap().with_feed_url(url)
}

const CHANNELS: [Channel; 3] = [Channel::Trades, Channel::Quotes, Channel::Book];

#[tokio::test]
async fn decodes_the_feed_and_detects_missed_trades() {
    let url = feed_server(&[
        r#"{"type":"subscriptions","channels":[]}"#,
        r#"{"type":"last_match","product_id":"BTC-USD","trade_id":5,"price":"1","size":"1"}"#,
        r#"{"type":"snapshot","product_id":"BTC-USD","bids":[["10","1"]],"asks":[["11","2"]]}"#,
        r#"{"type":"match","product_id":"BTC-USD","trade_id":8,"sequence":9,"price":"10.5","size":"0.1","time":"2026-01-01T00:00:00.5Z"}"#,
        r#"{"type":"l2update","product_id":"BTC-USD","changes":[["buy","10","0"]],"time":"2026-01-01T00:00:01Z"}"#,
        r#"{"type":"ticker","product_id":"BTC-USD","best_bid":"10","best_bid_size":"1","best_ask":"11","best_ask_size":"2"}"#,
    ])
    .await;
    let stream = coinbase(url)
        .stream(&[Instrument::new("BTC/USD").unwrap()], &CHANNELS)
        .await
        .unwrap();
    let data: Vec<EventData> = stream.map(|f| f.unwrap().data).collect().await;
    assert!(matches!(data[0], EventData::BookSnapshot(_)));
    assert!(matches!(data[1], EventData::Gap(Gap::Missed(2))));
    assert!(matches!(data[2], EventData::Trade(t) if t.id == 8 && t.price.to_string() == "10.5"));
    assert!(matches!(data[3], EventData::BookUpdate { .. }));
    assert!(matches!(data[4], EventData::Quote { .. }));
    assert_eq!(data.len(), 5);
}

#[tokio::test]
async fn a_refused_subscription_is_an_error() {
    let url = feed_server(&[r#"{"type":"error","message":"Failed to subscribe"}"#]).await;
    let result = coinbase(url)
        .stream(&[Instrument::new("BTC/USD").unwrap()], &CHANNELS)
        .await;
    assert!(matches!(result, Err(Error::Provider(_))));
}

/// Catches a missing TLS provider, which would panic only on a real connection.
#[tokio::test]
async fn secure_connections_can_be_configured() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("wss://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { drop(listener.accept().await) });
    let result = coinbase(url)
        .stream(&[Instrument::new("BTC/USD").unwrap()], &CHANNELS)
        .await;
    assert!(matches!(result, Err(Error::Transient(_))));
}
