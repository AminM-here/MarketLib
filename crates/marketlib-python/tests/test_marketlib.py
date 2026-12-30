"""Offline tests with the synthetic provider."""

import datetime as dt
import threading
import time
from decimal import Decimal

import marketlib
import pytest

SYMBOL = "FAKE/USD"
UTC = dt.timezone.utc


@pytest.fixture
def env(tmp_path):
    with marketlib.MarketEnv(str(tmp_path), providers=["fake"]) as env:
        yield env


def test_bars_are_exact_arrow_tables(env):
    table = env.bars(SYMBOL, 0, 300)
    assert table.num_rows == 5
    assert table.column_names == ["time", "open", "high", "low", "close", "volume"]
    assert table["open"][0].as_py() == Decimal("100")
    assert table["high"][0].as_py() == Decimal("100.05")
    assert table.schema.metadata[b"provider"] == b"fake"
    assert len(table.to_pandas()) == 5


def test_times_can_be_given_three_ways(env):
    start = dt.datetime(1970, 1, 1, tzinfo=UTC)
    tables = [
        env.bars(SYMBOL, 0, 120),
        env.bars(SYMBOL, start, start + dt.timedelta(minutes=2)),
        env.bars(SYMBOL, "1970-01-01T00:00:00Z", "1970-01-01T00:02:00"),
        env.bars("fake-usd", 0, 120),
        env.bars(SYMBOL, 0.0, 120.0),
    ]
    assert all(t.equals(tables[0]) for t in tables)


def test_trades_iteration_and_empty_results(env):
    assert env.trades(SYMBOL, 0, 60).num_rows == 6
    assert sum(t.num_rows for t in env.iter_trades(SYMBOL, 0, 7_200)) == 720
    assert sum(t.num_rows for t in env.iter_bars(SYMBOL, 0, 600)) == 10
    empty = env.bars(SYMBOL, 0, 0)
    assert empty.num_rows == 0 and "close" in empty.column_names


def test_cache_calls(env):
    with pytest.raises(marketlib.NotCachedError):
        env.bars(SYMBOL, 0, 300, cache="offline")
    env.prefetch(SYMBOL, 0, 300, "1m")
    assert env.bars(SYMBOL, 0, 300, cache="offline").num_rows == 5
    assert env.coverage(SYMBOL, 0, 300, "1m")[0]["missing"] == []
    env.invalidate(SYMBOL, 0, 300, "1m")
    assert len(env.coverage(SYMBOL, 0, 300, "1m")[0]["missing"]) == 1


def test_errors_are_typed(env):
    with pytest.raises(marketlib.UnknownInstrumentError):
        env.bars("NOPE/USD", 0, 60)
    with pytest.raises(marketlib.NoProviderError):
        env.bars(SYMBOL, 0, 60, provider="coinbase")
    for bad in [("BTCUSD", "1m"), (SYMBOL, "1x"), (SYMBOL, "0")]:
        with pytest.raises(ValueError):
            env.bars(bad[0], 0, 60, bad[1])
    with pytest.raises(ValueError):
        env.bars(SYMBOL, 60, 0)


def test_discovery_and_books(env):
    assert env.providers()[0]["id"] == "fake"
    assert env.instruments("fake") == [SYMBOL]
    assert env.instrument_info("fake", SYMBOL)["price_step"] == Decimal("0.01")
    book = env.order_book("fake", SYMBOL, 3)
    assert book["bids"][0] == (Decimal("99.99"), Decimal("1"))
    assert len(book["asks"]) == 3


def test_watch_delivers_recent_bars(env):
    since = int(time.time()) - 300
    table = next(env.watch_bars(SYMBOL, since))
    assert table.num_rows >= 4


def test_subscribe_record_and_replay(env):
    with env.subscribe("fake", [SYMBOL], ["trades", "quotes"], record=3600) as events:
        seen = [next(events) for _ in range(6)]
    assert {e["type"] for e in seen} == {"trade", "quote"}
    assert seen[0]["price"] == Decimal("100")
    assert list(events) == []
    time.sleep(0.6)
    recorded = [e for page in env.recorded("fake", SYMBOL, 0, 2**33) for e in page]
    assert recorded[:6] == seen
    assert env.health("fake")["events"] >= 6


def test_live_book(env):
    with env.live_book("fake", SYMBOL, 2) as book:
        assert book.wait(5.0)
        assert len(book.snapshot()["bids"]) == 2
    assert book.snapshot() is None


def test_waiting_releases_the_interpreter_lock(env):
    ticks = []
    done = threading.Event()

    def count():
        while not done.is_set():
            ticks.append(1)
            time.sleep(0.001)

    worker = threading.Thread(target=count)
    worker.start()
    with env.subscribe("fake", [SYMBOL]) as events:
        for _ in range(40):
            next(events)
    done.set()
    worker.join()
    assert len(ticks) > 20


def test_close_releases_the_cache(tmp_path):
    first = marketlib.MarketEnv(str(tmp_path), providers=["fake"])
    with pytest.raises(marketlib.StorageError):
        marketlib.MarketEnv(str(tmp_path), providers=["fake"])
    first.close()
    with pytest.raises(RuntimeError):
        first.providers()
    marketlib.MarketEnv(str(tmp_path), providers=["fake"]).close()


@pytest.mark.parametrize("provider", ["ramzinex", "abantether"])
def test_new_providers_load(tmp_path, provider):
    with marketlib.MarketEnv(str(tmp_path), providers=[provider]) as env:
        assert env.providers()[0]["id"] == provider


def test_tokens_are_checked(tmp_path):
    ok = marketlib.MarketEnv(str(tmp_path), providers=["nobitex"], tokens={"nobitex": "x"})
    ok.close()
    for providers, tokens in [
        (["fake"], {"fake": "x"}),
        (["fake"], {"nobitex": "x"}),
        (["bitpin"], {"bitpin": "x"}),
    ]:
        with pytest.raises(ValueError):
            marketlib.MarketEnv(str(tmp_path), providers=providers, tokens=tokens)
