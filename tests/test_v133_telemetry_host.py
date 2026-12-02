# -*- coding: utf-8 -*-
"""1.3.3: the statistics go to the self-hosted collector (Huawei Cloud, reached by IP), with its
self-signed certificate pinned in the app."""
import ssl
import unittest
from unittest import mock

from api import telemetry


class CollectorTest(unittest.TestCase):
    def test_default_collector_is_the_self_hosted_one(self):
        self.assertEqual(telemetry.TELEMETRY_URL, "https://113.44.140.180:8443/v1/report")
        self.assertIn("BEGIN CERTIFICATE", telemetry.TELEMETRY_CERT)

    def test_pinned_certificate_loads_and_checks_the_name(self):
        context = telemetry._pinned_context()
        self.assertTrue(context.check_hostname)
        self.assertEqual(context.verify_mode, ssl.CERT_REQUIRED)
        self.assertEqual(len(context.get_ca_certs()), 1)            # only the collector's certificate

    def post_with(self, url):
        seen = {}

        class Resp:
            status = 200
            def __enter__(self): return self
            def __exit__(self, *a): return False

        def fake(request, timeout, context=None):
            seen["context"] = context
            return Resp()

        with mock.patch("urllib.request.urlopen", fake):
            self.assertTrue(telemetry._post(url, {"v": 1}))
        return seen["context"]

    def test_default_address_uses_the_pinned_certificate(self):
        self.assertIsNotNone(self.post_with(telemetry.TELEMETRY_URL))

    def test_another_address_uses_the_system_certificates(self):
        self.assertIsNone(self.post_with("https://stats.example.com/v1/report"))


if __name__ == "__main__":
    unittest.main()
