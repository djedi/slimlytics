from django.apps import AppConfig


class SlimlyticsConfig(AppConfig):
    name = "slimlytics_django"
    verbose_name = "Slimlytics"

    def ready(self):
        from . import checks  # noqa: F401  (registers the system checks)
