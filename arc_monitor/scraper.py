"""Page scraping using Playwright (handles JS-rendered SPA content)."""
from __future__ import annotations

import hashlib
import logging
import re
from dataclasses import dataclass, asdict
from typing import Dict, List

from bs4 import BeautifulSoup
from playwright.sync_api import TimeoutError as PlaywrightTimeoutError
from playwright.sync_api import sync_playwright

logger = logging.getLogger(__name__)


# Heuristics — keywords that strongly suggest a quest / task / opportunity.
# Matched case-insensitively against item text.
QUEST_KEYWORDS = (
    "quest",
    "task",
    "challenge",
    "campaign",
    "bounty",
    "earn",
    "reward",
    "point",
    "badge",
    "complete",
    "submit",
    "deadline",
    "limited",
    "new",
    "live",
    "join",
    "register",
    "rsvp",
    "attend",
    "watch",
    "read",
    "follow",
    "share",
    "contribute",
    "opportunity",
)


@dataclass(frozen=True)
class QuestItem:
    """A single candidate quest / contribution opportunity."""

    url: str
    title: str
    text: str
    fingerprint: str

    def to_dict(self) -> dict:
        return asdict(self)


def _normalize(text: str) -> str:
    return re.sub(r"\s+", " ", text or "").strip()


def _fingerprint(url: str, text: str) -> str:
    h = hashlib.sha256()
    h.update(url.encode("utf-8"))
    h.update(b"\n")
    h.update(text.lower().encode("utf-8"))
    return h.hexdigest()[:16]


def _extract_items(url: str, html: str) -> List[QuestItem]:
    """Extract candidate quest items from a page.

    Strategy: collect short, action-oriented blocks from headings, list items,
    cards, and links. Then keep only those whose text matches at least one
    quest keyword. This is intentionally over-inclusive — a human reviews the
    notifications.
    """
    soup = BeautifulSoup(html, "html.parser")

    # Strip noise.
    for tag in soup(["script", "style", "noscript", "svg"]):
        tag.decompose()

    candidates: List[str] = []

    # Headings (likely section / quest titles).
    for tag in soup.find_all(["h1", "h2", "h3", "h4"]):
        candidates.append(tag.get_text(" ", strip=True))

    # List items (often used for task lists).
    for tag in soup.find_all("li"):
        candidates.append(tag.get_text(" ", strip=True))

    # Buttons / links with action verbs.
    for tag in soup.find_all(["a", "button"]):
        candidates.append(tag.get_text(" ", strip=True))

    # Generic card-ish containers.
    for tag in soup.find_all(attrs={"class": re.compile(r"(card|quest|task|tile)", re.I)}):
        candidates.append(tag.get_text(" ", strip=True))

    items: Dict[str, QuestItem] = {}
    for raw in candidates:
        text = _normalize(raw)
        if not text or len(text) < 6 or len(text) > 400:
            continue
        lower = text.lower()
        if not any(k in lower for k in QUEST_KEYWORDS):
            continue
        fp = _fingerprint(url, text)
        if fp in items:
            continue
        # Title = first line / sentence chunk.
        title = re.split(r"[.!?\n]", text, maxsplit=1)[0][:120].strip() or text[:120]
        items[fp] = QuestItem(url=url, title=title, text=text, fingerprint=fp)

    return list(items.values())


def fetch_page(url: str, *, headless: bool, timeout_ms: int) -> str:
    """Fetch fully-rendered HTML for a single URL using a headless browser."""
    logger.info("Fetching %s", url)
    with sync_playwright() as p:
        browser = p.chromium.launch(headless=headless)
        try:
            context = browser.new_context(
                user_agent=(
                    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 "
                    "(KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36"
                ),
                viewport={"width": 1366, "height": 900},
                locale="en-US",
            )
            page = context.new_page()
            page.set_default_timeout(timeout_ms)
            try:
                page.goto(url, wait_until="networkidle")
            except PlaywrightTimeoutError:
                logger.warning("networkidle timeout for %s, falling back to load", url)
                page.goto(url, wait_until="load")
            # Give SPAs a moment to hydrate.
            page.wait_for_timeout(2000)
            html = page.content()
            return html
        finally:
            browser.close()


def scrape(urls: List[str], *, headless: bool, timeout_ms: int) -> List[QuestItem]:
    """Scrape all configured URLs and return aggregated quest items."""
    all_items: List[QuestItem] = []
    for url in urls:
        try:
            html = fetch_page(url, headless=headless, timeout_ms=timeout_ms)
            items = _extract_items(url, html)
            logger.info("Found %d candidate item(s) on %s", len(items), url)
            all_items.extend(items)
        except Exception as exc:  # noqa: BLE001
            logger.exception("Failed to scrape %s: %s", url, exc)
    return all_items
