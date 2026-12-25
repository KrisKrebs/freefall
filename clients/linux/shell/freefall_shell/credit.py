"""What the Anthropic key has spent of its monthly credit.

Anthropic has no call that tells a key its remaining credit (the number is
only in the Console, platform.claude.com/spending/billing), so the shell
counts: the brain reports the tokens of every model call (`usage` event),
the prices below turn them into dollars, and the sum is kept for the
billing period. It is an estimate of this app's own spending: what else
uses the same Console organization is not seen here, which is why the
number can be set to what the Console shows.

When the credit is used up (by this count, or because the API says so) the
shell goes on with the ChatGPT subscription, which costs nothing per call.
"""

from __future__ import annotations

import json
from datetime import date
from pathlib import Path

# USD per million tokens (input, output), platform.claude.com/docs/en/about-claude/pricing, read 2026-12-25.
# Thinking is billed as output and screenshots as input; both are in the reported token counts.
PRICES = {
    "claude-opus-5-6": (4.0, 20.0),
    "claude-sonnet-5-6": (2.0, 10.0),
    "claude-haiku-5-5": (0.10, 0.50),
}
FAMILIES = (("opus", "claude-opus-5-6"), ("sonnet", "claude-sonnet-5-6"), ("haiku", "claude-haiku-5-5"))
# What the API answers when no credit is left ("Your credit balance is too low
# to access the Anthropic API."), and its error type for billing problems.
EXHAUSTED = ("credit balance is too low", "billing_error")


def cost(model: str, input_tokens: int, output_tokens: int) -> float:
    """Dollars for one call. A model without a price here is counted at the
    price of its family, an unknown one at the dearest: never too little."""
    price = PRICES.get(model)
    if price is None:
        family = next((known for name, known in FAMILIES if name in model), "claude-opus-5-6")
        price = PRICES[family]
    return (input_tokens * price[0] + output_tokens * price[1]) / 1_000_000


def exhausted(text: str) -> bool:
    low = text.lower()
    return "anthropic" in low and any(mark in low for mark in EXHAUSTED)


def period_start(today: date, day: int) -> date:
    """The first day of the billing period `today` is in; `day` is the day of
    the month on which the credit arrives (1 to 28)."""
    day = min(max(int(day or 1), 1), 28)
    if today.day >= day:
        return today.replace(day=day)
    year, month = (today.year, today.month - 1) if today.month > 1 else (today.year - 1, 12)
    return date(year, month, day)


def next_period(today: date, day: int) -> date:
    start = period_start(today, day)
    year, month = (start.year, start.month + 1) if start.month < 12 else (start.year + 1, 1)
    return date(year, month, start.day)


def take(path: Path) -> list[dict]:
    """The calls the brain wrote down since the last look (usage.py), each
    once: the file is taken away before it is read."""
    taken = path.with_suffix(".taken")
    try:
        path.replace(taken)
        lines = taken.read_text().splitlines()
        taken.unlink()
    except OSError:
        return []
    out = []
    for line in lines:
        try:
            entry = json.loads(line)
        except ValueError:
            continue
        if isinstance(entry, dict):
            out.append(entry)
    return out


class Ledger:
    """The dollars spent in the current billing period, in one small file."""

    def __init__(self, path: Path, budget: float = 200.0, day: int = 1):
        self.path, self.budget, self.day = path, float(budget), day
        self.period, self.spent = "", 0.0
        try:
            data = json.loads(path.read_text())
            self.period, self.spent = str(data["period"]), float(data["spent"])
        except (OSError, ValueError, KeyError, TypeError):
            pass

    def roll(self, today: date | None = None) -> bool:
        """Start a new period when its day has come. True: the credit is new."""
        start = period_start(today or date.today(), self.day).isoformat()
        if start == self.period:
            return False
        first = not self.period
        self.period, self.spent = start, 0.0
        self.save()
        return not first

    def add(self, dollars: float) -> None:
        self.spent += max(0.0, dollars)
        self.save()

    @property
    def left(self) -> float:
        return max(0.0, self.budget - self.spent)

    def set_left(self, dollars: float) -> None:
        """What the Console shows as left, typed in by the user."""
        self.spent = min(self.budget, max(0.0, self.budget - dollars))
        self.save()

    def save(self) -> None:
        try:
            self.path.parent.mkdir(parents=True, exist_ok=True)
            tmp = self.path.with_suffix(".tmp")
            tmp.write_text(json.dumps({"period": self.period, "spent": round(self.spent, 6)}) + "\n")
            tmp.replace(self.path)
        except OSError:
            pass
