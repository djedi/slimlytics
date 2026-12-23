"""Installation diagnostics for ``manage.py check``. Messages never contain setting values."""

from django.contrib.staticfiles import finders
from django.core.checks import Error, Warning, register

from .conf import load

HINTS = {
    "E001": "Use the public write key from Slimlytics Settings. Keep API tokens in a separate "
    "setting that is never rendered, and rotate this one if it was ever deployed.",
    "E002": "Copy the write key from Slimlytics Settings.",
    "E004": "Environment variables are strings; convert them to booleans in settings.py.",
    "E006": "This dictionary is rendered into every page. Keep private settings elsewhere.",
}


@register("slimlytics")
def check_slimlytics(app_configs, **kwargs):
    public, problems = load()
    messages = [
        Error(problem.message, hint=HINTS.get(problem.id), id=f"slimlytics.{problem.id}")
        for problem in problems
    ]
    if not messages and not public["write_key"] and not public["disabled"]:
        messages.append(
            Warning(
                "SLIMLYTICS['WRITE_KEY'] is not set, so nothing is collected.",
                hint="Set the site write key, or set SLIMLYTICS['DISABLED'] = True.",
                id="slimlytics.W001",
            )
        )
    if not finders.find("slimlytics_django/slimlytics.js"):
        messages.append(
            Warning(
                "The Slimlytics static script was not found.",
                hint="Run `npm ci && npm run build` in the tracker directory, then reinstall "
                "slimlytics-django.",
                id="slimlytics.W002",
            )
        )
    return messages
