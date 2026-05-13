"""Persistent state — fingerprints of items already seen and notified."""
from __future__ import annotations

import json
import logging
import os
from dataclasses import dataclass, field
from typing import Dict, List, Set

from .scraper import QuestItem

logger = logging.getLogger(__name__)


@dataclass
class State:
    seen: Set[str] = field(default_factory=set)
    last_run_utc: str = ""

    def to_dict(self) -> dict:
        return {"seen": sorted(self.seen), "last_run_utc": self.last_run_utc}

    @classmethod
    def from_dict(cls, data: dict) -> "State":
        return cls(
            seen=set(data.get("seen", [])),
            last_run_utc=data.get("last_run_utc", ""),
        )


def load_state(path: str) -> State:
    if not os.path.exists(path):
        logger.info("No prior state at %s — starting fresh.", path)
        return State()
    try:
        with open(path, "r", encoding="utf-8") as f:
            data = json.load(f)
        return State.from_dict(data)
    except (OSError, json.JSONDecodeError) as exc:
        logger.warning("State file unreadable (%s); starting fresh.", exc)
        return State()


def save_state(path: str, state: State) -> None:
    os.makedirs(os.path.dirname(path) or ".", exist_ok=True)
    with open(path, "w", encoding="utf-8") as f:
        json.dump(state.to_dict(), f, indent=2)
    logger.info("State saved → %s (%d fingerprints)", path, len(state.seen))


def diff_new(items: List[QuestItem], state: State) -> List[QuestItem]:
    """Return items whose fingerprint is not yet in state.seen.

    De-duplicates by fingerprint within the current batch as well.
    """
    new: Dict[str, QuestItem] = {}
    for item in items:
        if item.fingerprint in state.seen:
            continue
        if item.fingerprint in new:
            continue
        new[item.fingerprint] = item
    return list(new.values())
