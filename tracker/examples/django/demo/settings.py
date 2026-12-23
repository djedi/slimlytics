"""Local demonstration settings. Not for production."""

import os

from django.core.management.utils import get_random_secret_key


def env_flag(name):
    value = os.environ.get(name, "false").lower()
    # Anything else stays a string, which `manage.py check` reports and the tag treats as disabled.
    return {"true": True, "false": False}.get(value, value)


SECRET_KEY = get_random_secret_key()  # new on every start; nothing is persisted here
DEBUG = True
ALLOWED_HOSTS = ["127.0.0.1", "localhost"]
ROOT_URLCONF = "demo.urls"
INSTALLED_APPS = ["django.contrib.staticfiles", "slimlytics_django", "demo"]
MIDDLEWARE = ["django.middleware.security.SecurityMiddleware"]
TEMPLATES = [
    {"BACKEND": "django.template.backends.django.DjangoTemplates", "APP_DIRS": True}
]
STATIC_URL = "/static/"

# Public, browser-safe settings only: all of this is rendered into every page.
SLIMLYTICS = {
    "WRITE_KEY": os.environ.get("SLIMLYTICS_WRITE_KEY", ""),
    "ENDPOINT": os.environ.get("SLIMLYTICS_ENDPOINT", "http://localhost:8080/api/collect"),
    "REQUIRE_CONSENT": env_flag("SLIMLYTICS_REQUIRE_CONSENT"),
    "DISABLED": env_flag("SLIMLYTICS_DISABLED"),
}
