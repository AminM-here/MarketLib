use axum::{body::Body, http::Request};
use futures::StreamExt;
use marketlib_adapters::fake::FakeAdapter;
use marketlib_core::MarketEnv;
use marketlib_storage::MemoryStore;
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_tungstenite::connect_async;
use tower::ServiceExt;

async fn get(uri: &str) -> (u16, Value) {
    let env = MarketEnv::builder(MemoryStore::default())
        .adapter(FakeAdapter::default())
        .build()
        .unwrap();
    let request = Request::get(uri).body(Body::empty()).unwrap();
    let response = marketlib_server::router(env).oneshot(request).await.unwrap();
    let status = response.status().as_u16();
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

#[tokio::test]
async fn returns_bars() {
    let (status, body) = get("/v1/bars?instrument=FAKE/USD&resolution=1m&start=0&end=300").await;
    assert_eq!(status, 200);
    assert_eq!(body["provider"], "fake");
    assert_eq!(body["bars"].as_array().unwrap().len(), 5);
    assert_eq!(body["bars"][0]["open"], "100");
}

#[tokio::test]
async fn lists_providers_and_instruments() {
    assert_eq!(get("/v1/providers").await.1[0]["id"], "fake");
    assert_eq!(get("/v1/instruments?provider=fake").await.1[0], "FAKE/USD");
}

#[tokio::test]
async fn rejects_bad_requests() {
    let cases = [
        ("instrument=FAKE/USD&resolution=0&start=0&end=60", 400),
        ("instrument=FAKE/USD&resolution=1x&start=0&end=60", 400),
        ("instrument=FAKE/USD&resolution=1m&start=60&end=0", 400),
        ("instrument=FAKE/USD&resolution=1m&start=0&end=600060", 400),
        // Long, unusual resolutions would be built from years of trades.
        ("instrument=FAKE/USD&resolution=86401s&start=0&end=8640100", 400),
        ("instrument=FAKE/USD&resolution=1d&start=0&end=200000000", 400),
        ("instrument=NOPE&resolution=1m&start=0&end=60", 400),
        ("instrument=NOPE/USD&resolution=1m&start=0&end=60", 404),
        (
            "instrument=FAKE/USD&resolution=1m&start=0&end=60&provider=none",
            404,
        ),
        ("instrument=FAKE/USD", 400),
    ];
    for (query, expected) in cases {
        assert_eq!(get(&format!("/v1/bars?{query}")).await.0, expected, "{query}");
    }
}

#[tokio::test]
async fn returns_order_book_rules_trades_and_health() {
    let (status, book) = get("/v1/orderbook?provider=fake&instrument=FAKE/USD&depth=2").await;
    assert_eq!(status, 200);
    assert_eq!(book["bids"], serde_json::json!([["99.99", "1"], ["99.98", "1"]]));
    assert_eq!(book["asks"][0][0], "100.01");

    let rules = get("/v1/instrument?provider=fake&instrument=FAKE/USD").await.1;
    assert_eq!(rules["price_step"], "0.01");

    let trades = get("/v1/trades?instrument=FAKE/USD&start=0&end=60").await.1;
    assert_eq!(trades["trades"].as_array().unwrap().len(), 6);
    assert_eq!(trades["trades"][1]["time_ms"], 10_000);

    assert_eq!(get("/v1/health?provider=fake").await.1["connected"], 0);
    assert_eq!(get("/v1/providers").await.1[0]["channels"][2], "book");
}

#[tokio::test]
async fn rejects_bad_market_requests() {
    let cases = [
        ("orderbook?provider=fake&instrument=FAKE/USD&depth=0", 400),
        ("orderbook?provider=fake&instrument=FAKE/USD&depth=501", 400),
        ("orderbook?provider=none&instrument=FAKE/USD", 404),
        ("orderbook?instrument=FAKE/USD", 400),
        ("instrument?provider=fake&instrument=NOPE/USD", 404),
        ("trades?instrument=FAKE/USD&start=0&end=3601", 400),
        ("health?provider=none", 404),
    ];
    for (path, expected) in cases {
        assert_eq!(get(&format!("/v1/{path}")).await.0, expected, "{path}");
    }
}

/// A real listener, since a WebSocket needs a connection.
async fn serve() -> String {
    let env = MarketEnv::builder(MemoryStore::default())
        .adapter(FakeAdapter::default())
        .build()
        .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, marketlib_server::router(env)).await });
    address.to_string()
}

async fn http_status(address: &str, path: &str) -> String {
    let mut socket = tokio::net::TcpStream::connect(address).await.unwrap();
    let request = format!("GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n");
    socket.write_all(request.as_bytes()).await.unwrap();
    let mut reply = String::new();
    socket.read_to_string(&mut reply).await.unwrap();
    reply
}

#[tokio::test]
async fn streams_live_events_and_unsubscribes_when_the_client_leaves() {
    let address = serve().await;
    let url = format!("ws://{address}/v1/live?provider=fake&instruments=FAKE/USD&channels=trades,book");
    let (mut socket, _) = connect_async(url).await.unwrap();
    let mut kinds = Vec::new();
    while kinds.len() < 3 {
        let text = socket.next().await.unwrap().unwrap().into_text().unwrap();
        let event: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(event["instrument"], "FAKE/USD");
        kinds.push(event["type"].as_str().unwrap().to_string());
    }
    assert_eq!(kinds, ["book_snapshot", "trade", "book_update"]);
    let health = "/v1/health?provider=fake";
    assert!(http_status(&address, health).await.contains(r#""connected":1"#));
    socket.close(None).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert!(http_status(&address, health).await.contains(r#""connected":0"#));

    let bad = format!("ws://{address}/v1/live?provider=fake&instruments=NOPE/USD");
    let refused = connect_async(bad).await.unwrap_err();
    assert!(refused.to_string().contains("404"), "{refused}");
}
