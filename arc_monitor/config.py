"""Configuration loaded from environment variables / .env file."""
from __future__ import annotations

import os
from dataclasses import dataclass, field
from typing import List

from dotenv import load_dotenv

load_dotenv()


def _split_csv(value: str) -> List[str]:
    return [item.strip() for item in value.split(",") if item.strip()]


@dataclass
class Config:
    telegram_bot_token: str = field(
        default_factory=lambda: os.getenv("TELEGRAM_BOT_TOKEN", "").strip()
    )
    telegram_chat_id: str = field(
        default_factory=lambda: os.getenv("TELEGRAM_CHAT_ID", "").strip()
    )
    target_urls: List[str] = field(
        default_factory=lambda: _split_csv(
            os.getenv(
                "ARC_TARGET_URLS",
                "https://community.arc.network/home/contributors/contribution-rules",
            )
        )
    )
    state_file: str = field(
        default_factory=lambda: os.getenv("STATE_FILE", "data/state.json")
    )
    notify_on_first_run: bool = field(
        default_factory=lambda: os.getenv("NOTIFY_ON_FIRST_RUN", "false").lower()
        == "true"
    )
    headless: bool = field(
        default_factory=lambda: os.getenv("HEADLESS", "true").lower() == "true"
    )
    page_timeout_ms: int = field(
        default_factory=lambda: int(os.getenv("PAGE_TIMEOUT_MS", "45000"))
    )

    def validate(self) -> List[str]:
        """Return list of human-readable errors (empty = OK)."""
        errors: List[str] = []
        if not self.telegram_bot_token:
            errors.append("TELEGRAM_BOT_TOKEN is missing")
        if not self.telegram_chat_id:
            errors.append("TELEGRAM_CHAT_ID is missing")
        if not self.target_urls:
            errors.append("ARC_TARGET_URLS is empty")
        return errors
