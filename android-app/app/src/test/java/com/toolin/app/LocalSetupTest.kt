package com.toolin.app

import com.toolin.app.data.api.ApiKeyValidation
import com.toolin.app.data.api.KeyCheck
import com.toolin.app.data.repo.Channel
import com.toolin.app.data.repo.PairingCode
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class LocalSetupTest {
    @Test fun validatesChannelAndPortRanges() {
        assertEquals("192.168.1.8:18945", Channel.Lan.endpoint("192.168.1.8:18945"))
        assertEquals("100.127.0.10:65535", Channel.Tailscale.endpoint("100.127.0.10:65535"))
        assertNull(Channel.Tailscale.endpoint("100.128.0.10:18945"))
        assertNull(Channel.Lan.endpoint("8.8.8.8:18945"))
        assertNull(Channel.Lan.endpoint("192.168.1.8:65536"))
        assertNull(Channel.Lan.endpoint("192.168.1.8:0"))
        assertNull(Channel.Lan.endpoint("https://192.168.1.8:18945"))
    }

    @Test fun buildsDraftWithoutPairingCredentials() {
        val parsed = PairingCode.parse(pairing, 1_730_000_000_000) as PairingCode.Available
        assertEquals("Fixture PC", parsed.draft.name)
        assertEquals("192.168.1.8:18945", parsed.draft.address(Channel.Lan))
        assertEquals("100.64.0.10:18945", parsed.draft.address(Channel.Tailscale))
        assertFalse(parsed.toString().contains("fixture-one-time-token"))
        assertFalse(parsed.toString().contains("JBSWY3DPEHPK3PXP"))
    }

    @Test fun distinguishesExpiredAndMalformedCodes() {
        assertEquals(PairingCode.Expired, PairingCode.parse(pairing, 1_730_000_300_000))
        assertEquals(PairingCode.Invalid, PairingCode.parse("not-json", 1))
        assertEquals(PairingCode.Invalid, PairingCode.parse(pairing.replace(":18945", ":18946"), 1))
        assertEquals(PairingCode.Invalid, PairingCode.parse(pairing.replace("fixture-one-time-token", ""), 1))
    }

    @Test fun onlyAnExactTlsFingerprintEnablesRealPairing() {
        val pinned = pairing.replace("\"expires_at\"", "\"tls_cert_sha256\": \"${"ab".repeat(32)}\",\n\"expires_at\"")
        val code = PairingCode.parse(pinned, 1_730_000_000_000) as PairingCode.Available
        assertEquals("ab".repeat(32), code.offer?.pin)
        assertFalse(code.toString().contains("fixture-one-time-token"))
        assertEquals(PairingCode.Invalid, PairingCode.parse(pinned.replace("ab".repeat(32), "wrong-pin"), 1_730_000_000_000))
    }

    @Test fun distinguishesAuthenticationFailureFromAnInconclusiveCheck() {
        assertEquals(KeyCheck.Valid, ApiKeyValidation.classify("valid"))
        assertEquals(KeyCheck.Invalid, ApiKeyValidation.classify("invalid"))
        assertEquals(KeyCheck.AccessLimited, ApiKeyValidation.classify("access_limited"))
        assertEquals(KeyCheck.NetworkUnavailable, ApiKeyValidation.classify(null))
        assertEquals(KeyCheck.RateLimited, ApiKeyValidation.classify("rate_limited"))
    }

    private val pairing = """{
        "device_id": "1c810d50-6235-4a4f-940e-d2d084bc317b",
        "device_name": "Fixture PC",
        "lan_addr": "192.168.1.8:18945",
        "tailscale_addr": "100.64.0.10:18945",
        "port": 18945,
        "pairing_token": "fixture-one-time-token",
        "secret_b32": "JBSWY3DPEHPK3PXP",
        "expires_at": 1730000300000
    }""".trimIndent()
}
