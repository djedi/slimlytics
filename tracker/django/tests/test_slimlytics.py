import secrets
import uuid
from html.parser import HTMLParser
from unittest import mock

from django.core.checks import Error, Warning
from django.template import Context, Template
from django.test import SimpleTestCase, override_settings
from django.utils.functional import SimpleLazyObject

from slimlytics_django.checks import check_slimlytics
from slimlytics_django.conf import PRIVATE_PREFIXES

ASSET = "slimlytics_django.checks.finders.find"


class Tags(HTMLParser):
    def __init__(self, html):
        super().__init__()
        self.meta, self.scripts, self.names = {}, [], []
        self.feed(html)

    def handle_starttag(self, tag, attrs):
        attrs = dict(attrs)
        self.names.append(tag)
        if tag == "meta":
            self.meta[attrs["name"].removeprefix("slimlytics-")] = attrs["content"]
        elif tag == "script":
            self.scripts.append(attrs)


def render(source="{% load slimlytics %}{% slimlytics %}", **context):
    html = Template(source).render(Context(context))
    return html, Tags(html)


def configured(**options):
    return override_settings(SLIMLYTICS={"WRITE_KEY": str(uuid.uuid4()), **options})


def private_credential():
    return secrets.choice(PRIVATE_PREFIXES) + secrets.token_urlsafe(24)


class TagTests(SimpleTestCase):
    def test_nonce_stays_one_attribute_when_parent_disables_autoescape(self):
        source = '{% load slimlytics %}{% autoescape off %}{% slimlytics nonce=value %}{% endautoescape %}'
        value = 'abc" onload="unexpected'
        with configured():
            _, tags = render(source, value=value)
            self.assertEqual(tags.scripts[0]["nonce"], value)
            self.assertNotIn("onload", tags.scripts[0])

    def test_endpoint_path_never_exposes_a_private_credential(self):
        for prefix in PRIVATE_PREFIXES:
            token = prefix + secrets.token_hex(16)
            with self.subTest(prefix=prefix), configured(ENDPOINT=f"/collect/{token}"):
                html, tags = render()
                self.assertNotIn(token, html)
                self.assertEqual(tags.meta["disabled"], "true")

    def test_renders_public_settings_and_static_script(self):
        key = str(uuid.uuid4())
        with override_settings(
            SLIMLYTICS={
                "WRITE_KEY": key,
                "ENDPOINT": "https://analytics.example/api/collect",
                "REQUIRE_CONSENT": True,
                "GPC_MODE": "deny",
            }
        ):
            _, tags = render()
        self.assertEqual(
            tags.meta,
            {
                "write-key": key,
                "endpoint": "https://analytics.example/api/collect",
                "append-write-key": "true",
                "require-consent": "true",
                "disabled": "false",
                "gpc-mode": "deny",
            },
        )
        self.assertEqual(len(tags.scripts), 1)
        self.assertEqual(tags.scripts[0]["src"], "/static/slimlytics_django/slimlytics.js")
        self.assertIn("defer", tags.scripts[0])
        self.assertNotIn("nonce", tags.scripts[0])

    def test_nonce_is_rendered_even_when_lazy_and_falsy(self):
        class LazyNonce(SimpleLazyObject):
            # Django's CSP nonce is falsy until something renders it.
            def __bool__(self):
                return False

        nonce = secrets.token_urlsafe(16)
        source = "{% load slimlytics %}{% slimlytics nonce=csp_nonce %}"
        with configured():
            _, tags = render(source, csp_nonce=LazyNonce(lambda: nonce))
            self.assertEqual(tags.scripts[0]["nonce"], nonce)
            _, tags = render(source)  # no CSP context processor
            self.assertNotIn("nonce", tags.scripts[0])

    def test_private_credential_never_reaches_html(self):
        token = private_credential()
        for options in (
            {"WRITE_KEY": token},
            {"ENDPOINT": f"https://analytics.example/{token}?token={token}"},
            {"ENDPOINT": f"https://user:{token}@analytics.example/"},
            {"GPC_MODE": token},
            {"API_TOKEN": token},
            {"DISABLED": token},
        ):
            with self.subTest(option=list(options)), configured(**options):
                html, tags = render()
                self.assertNotIn(token, html)
                self.assertTrue(
                    tags.meta["write-key"] == "" or tags.meta["disabled"] == "true"
                )

    def test_unsafe_endpoints_and_ambiguous_flags_fail_closed(self):
        for options in (
            {"ENDPOINT": "javascript:alert(1)"},
            {"ENDPOINT": '/collect"><script>alert(1)</script>'},
            {"ENDPOINT": "//analytics.example/collect"},
            {"ENDPOINT": "https://analytics.example/a b"},
            {"ENDPOINT": "https://analytics.example:port/"},
            {"ENDPOINT": '"><script>alert(1)</script>'},
            {"ENDPOINT": "/collect\\x"},
            {"ENDPOINT": None},
            {"REQUIRE_CONSENT": "false"},
            {"APPEND_WRITE_KEY": 1},
            {"GPC_MODE": "off"},
            {"REQUIRE_CONSNT": True},
        ):
            with self.subTest(options=options), configured(**options):
                _, tags = render()
                self.assertEqual(tags.meta["disabled"], "true")
                self.assertEqual(tags.names.count("script"), 1)

    @override_settings()
    def test_missing_or_malformed_settings_render_without_a_key(self):
        from django.conf import settings

        del settings.SLIMLYTICS
        self.assertEqual(render()[1].meta["write-key"], "")
        with override_settings(SLIMLYTICS="not a dict"):
            self.assertEqual(render()[1].meta["disabled"], "true")


@mock.patch(ASSET, return_value="/found.js")
class CheckTests(SimpleTestCase):
    def ids(self):
        return [message.id for message in check_slimlytics(None)]

    def test_valid_configuration_passes(self, _find):
        for options in ({}, {"ENDPOINT": "/metrics"}, {"ENDPOINT": "http://localhost:8080/api/collect"}):
            with self.subTest(options=options), configured(**options):
                self.assertEqual(self.ids(), [])

    def test_missing_key_warns_unless_disabled(self, _find):
        with override_settings(SLIMLYTICS={}):
            messages = check_slimlytics(None)
            self.assertEqual([m.id for m in messages], ["slimlytics.W001"])
            self.assertIsInstance(messages[0], Warning)
        with override_settings(SLIMLYTICS={"DISABLED": True}):
            self.assertEqual(self.ids(), [])

    def test_errors_are_specific_and_never_contain_values(self, _find):
        token = private_credential()
        cases = {
            "slimlytics.E001": {"WRITE_KEY": token},
            "slimlytics.E002": {"WRITE_KEY": secrets.token_hex(8)},
            "slimlytics.E003": {"ENDPOINT": f"https://user:{token}@analytics.example/"},
            "slimlytics.E004": {"DISABLED": token},
            "slimlytics.E005": {"GPC_MODE": token},
            "slimlytics.E006": {"API_TOKEN": token},
        }
        for expected, options in cases.items():
            with self.subTest(expected), configured(**options):
                messages = check_slimlytics(None)
                self.assertEqual([m.id for m in messages], [expected])
                self.assertIsInstance(messages[0], Error)
                self.assertNotIn(token, str(messages[0]))
        with override_settings(SLIMLYTICS=[token]):
            self.assertEqual(self.ids(), ["slimlytics.E007"])

    def test_missing_script_asset_warns(self, find):
        find.return_value = None
        with configured():
            self.assertEqual(self.ids(), ["slimlytics.W002"])
