"""Telegram notifier — pushes new quest items to a chat."""
from __future__ import annotations

import html
import logging
from typing import List

import requests

from .scraper import QuestItem

logger = logging.getLogger(__name__)

TELEGRAM_API = "https://api.telegram.org/bot{token}/sendMessage"
MAX_MSG_LEN = 3800  # Telegram limit is 4096; leave headroom.


class TelegramNotifier:
    def __init__(self, token: str, chat_id: str) -> None:
        self.token = token
        self.chat_id = chat_id

    def _post(self, text: str) -> None:
        url = TELEGRAM_API.format(token=self.token)
        resp = requests.post(
            url,
            data={
                "chat_id": self.chat_id,
                "text": text,
                "parse_mode": "HTML",
                "disable_web_page_preview": "false",
            },
            timeout=20,
        )
        if not resp.ok:
            logger.error("Telegram error %s: %s", resp.status_code, resp.text)
            resp.raise_for_status()

    def send_new_quests(self, items: List[QuestItem]) -> None:
        if not items:
            return

        header = f"<b>Arc Quest Monitor</b>\n{len(items)} update(s) detected\n\n"
        chunks: List[str] = []
        current = header

        for idx, item in enumerate(items, start=1):
            block = (
                f"<b>{idx}. {html.escape(item.title)}</b>\n"
                f"{html.escape(item.text[:500])}\n"
                f'<a href="{html.escape(item.url)}">Buka halaman</a>\n\n'
            )
            if len(current) + len(block) > MAX_MSG_LEN:
                chunks.append(current)
                current = block
            else:
                current += block
        if current.strip():
            chunks.append(current)

        for chunk in chunks:
            self._post(chunk)
        logger.info("Sent %d Telegram message(s) for %d item(s)", len(chunks), len(items))

    def send_status(self, text: str) -> None:
        self._post(f"<b>Arc Quest Monitor</b>\n{html.escape(text)}")
