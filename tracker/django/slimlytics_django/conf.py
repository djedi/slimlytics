"""Reads and validates ``settings.SLIMLYTICS``.

Everything here is rendered into public HTML, so invalid values are dropped rather than passed on:
a rejected write key or endpoint is blanked, and any mistake disables collection. Problems describe
the setting only and never include its value.
"""

import re
from typing import NamedTuple
from urllib.parse import unquote, urlsplit

from django.conf import settings

DEFAULTS = {
    "WRITE_KEY": "",
    "ENDPOINT": "/api/collect",
    "APPEND_WRITE_KEY": True,
    "REQUIRE_CONSENT": False,
    "DISABLED": False,
    "GPC_MODE": None,
}
FLAGS = ("APPEND_WRITE_KEY", "REQUIRE_CONSENT", "DISABLED")
# Keep in step with PRIVATE_PREFIXES in tracker/src/nextjs.ts (checked by the tracker tests).
PRIVATE_PREFIXES = ("slyt_", "slrt_", "sk_", "rk_")

_UUID = re.compile(r"[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}", re.IGNORECASE)
_ENDPOINT = re.compile(r'(?:https?://(?!/)|/(?!/))[^"<>@?#\\\s\x00-\x1f]*', re.IGNORECASE)


class Problem(NamedTuple):
    id: str
    message: str


def _is_public_endpoint(value):
    if not isinstance(value, str) or not _ENDPOINT.fullmatch(value):
        return False
    decoded = unquote(value).lower()
    if any(prefix in decoded for prefix in PRIVATE_PREFIXES):
        return False
    try:
        parts = urlsplit(value)
        parts.port  # noqa: B018  (raises ValueError when malformed)
    except ValueError:
        return False
    return not parts.scheme or bool(parts.hostname)


def load():
    """Return ``(public settings for the template, problems)``."""
    configured = getattr(settings, "SLIMLYTICS", {})
    problems = []
    if not isinstance(configured, dict):
        problems.append(Problem("E007", "SLIMLYTICS must be a dictionary."))
        configured = {}
    options = {**DEFAULTS, **configured}

    key = str(options["WRITE_KEY"] or "").strip()  # str() accepts uuid.UUID
    if key.lower().startswith(PRIVATE_PREFIXES):
        problems.append(Problem("E001", "SLIMLYTICS['WRITE_KEY'] is a private credential."))
        key = ""
    elif key and not _UUID.fullmatch(key):
        problems.append(Problem("E002", "SLIMLYTICS['WRITE_KEY'] is not a site write key (a UUID)."))
        key = ""

    if not _is_public_endpoint(options["ENDPOINT"]):
        problems.append(
            Problem(
                "E003",
                "SLIMLYTICS['ENDPOINT'] must be a public HTTP(S) URL or root-relative path "
                "without credentials, query or fragment.",
            )
        )
        options["ENDPOINT"] = ""
    for flag in FLAGS:
        if not isinstance(options[flag], bool):
            problems.append(Problem("E004", f"SLIMLYTICS['{flag}'] must be True or False."))
            options[flag] = DEFAULTS[flag]
    if options["GPC_MODE"] not in (None, "reduce", "deny"):
        problems.append(Problem("E005", "SLIMLYTICS['GPC_MODE'] must be 'reduce' or 'deny'."))
        options["GPC_MODE"] = None
    if set(configured) - set(DEFAULTS):
        # A misspelled REQUIRE_CONSENT must not silently collect.
        problems.append(
            Problem("E006", f"SLIMLYTICS has unknown options; use only {', '.join(DEFAULTS)}.")
        )

    public = {name.lower(): options[name] for name in DEFAULTS}
    public.update(write_key=key, disabled=options["DISABLED"] or bool(problems))
    return public, problems
