use axum::{body::Body, http::Request};
use marketlib_adapters::fake::FakeAdapter;
use marketlib_core::MarketEnv;
use marketlib_storage::MemoryStore;
use serde_json::Value;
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
