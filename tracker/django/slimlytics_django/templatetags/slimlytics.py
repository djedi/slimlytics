from django import template

from ..conf import load

register = template.Library()


@register.inclusion_tag("slimlytics_django/tag.html")
def slimlytics(nonce=None):
    """Render public settings and the tracker script: ``{% slimlytics nonce=csp_nonce %}``."""
    public, _problems = load()
    # str() first: Django's lazy CSP nonce is falsy until it has been rendered.
    return {**public, "nonce": "" if nonce is None else str(nonce)}
