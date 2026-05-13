"""Entry point — wire scraper → diff → notifier → state save."""
from __future__ import annotations

import logging
import sys
from datetime import datetime, timezone

from .config import Config
from .notifier import TelegramNotifier
from .scraper import scrape
from .storage import diff_new, load_state, save_state


def setup_logging() -> None:
    logging.basicConfig(
        level=logging.INFO,
        format="%(asctime)s [%(levelname)s] %(name)s: %(message)s",
    )


def run() -> int:
    setup_logging()
    log = logging.getLogger("arc_monitor")

    cfg = Config()
    errors = cfg.validate()
    if errors:
        for err in errors:
            log.error("Config error: %s", err)
        return 2

    log.info("Targets: %s", cfg.target_urls)

    items = scrape(
        cfg.target_urls,
        headless=cfg.headless,
        timeout_ms=cfg.page_timeout_ms,
    )
    log.info("Scraped %d candidate items total", len(items))

    state = load_state(cfg.state_file)
    is_first_run = not state.seen
    new_items = diff_new(items, state)
    log.info("New items vs prior state: %d (first_run=%s)", len(new_items), is_first_run)

    notifier = TelegramNotifier(cfg.telegram_bot_token, cfg.telegram_chat_id)

    if new_items:
        if is_first_run and not cfg.notify_on_first_run:
            log.info(
                "First run — recording baseline of %d item(s) WITHOUT notifying. "
                "Set NOTIFY_ON_FIRST_RUN=true to override.",
                len(new_items),
            )
        else:
            try:
                notifier.send_new_quests(new_items)
            except Exception as exc:  # noqa: BLE001
                log.exception("Telegram notification failed: %s", exc)
                # Continue so we still persist state — no infinite re-send.

    # Update state with everything we saw this run.
    for item in items:
        state.seen.add(item.fingerprint)
    state.last_run_utc = datetime.now(timezone.utc).isoformat(timespec="seconds")
    save_state(cfg.state_file, state)

    return 0


if __name__ == "__main__":
    sys.exit(run())
