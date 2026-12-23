import uuid

from django.test import SimpleTestCase, override_settings


class ExampleTests(SimpleTestCase):
    def test_every_page_renders_one_installation(self):
        key = str(uuid.uuid4())
        with override_settings(SLIMLYTICS={"WRITE_KEY": key, "REQUIRE_CONSENT": True}):
            for path in ("/", "/pricing/"):
                with self.subTest(path):
                    response = self.client.get(path)
                    self.assertContains(response, f'name="slimlytics-write-key" content="{key}"', 1)
                    self.assertContains(response, 'name="slimlytics-require-consent" content="true"', 1)
                    self.assertContains(response, "/static/slimlytics_django/slimlytics.js", 1)
                    html = response.content.decode()
                    self.assertLess(html.index("slimlytics.js"), html.index("demo/site.js"))
