package io.github.modularchat.pierogiedition;

import static org.junit.Assert.*;
import org.junit.Test;

public class LocalHostServiceTest {

    @Test
    public void normalizeHealthUrl_acceptsPrivateLanHttpAndPublicHttpsOnly() {
        assertEquals("http://192.168.1.50:3000/api/health",
            LocalHostService.normalizeHealthUrl("http://192.168.1.50:3000"));
        assertEquals("http://10.0.0.5:3000/api/health",
            LocalHostService.normalizeHealthUrl(" http://10.0.0.5:3000/ "));
        assertEquals("http://172.16.4.2:3000/api/health",
            LocalHostService.normalizeHealthUrl("http://172.16.4.2:3000"));
        assertEquals("http://172.31.255.254:3000/api/health",
            LocalHostService.normalizeHealthUrl("http://172.31.255.254:3000"));
        assertEquals("http://my-pc.local:3000/api/health",
            LocalHostService.normalizeHealthUrl("http://my-pc.local:3000"));
        assertEquals("https://chat.example.com/api/health",
            LocalHostService.normalizeHealthUrl("https://chat.example.com"));
        assertEquals("https://chat.example.com:8443/api/health",
            LocalHostService.normalizeHealthUrl("https://chat.example.com:8443/"));
    }

    @Test
    public void normalizeHealthUrl_rejectsLoopbackPublicHttpCredentialsAndPaths() {
        String[] rejected = {
            null, "", "   ",
            "http://127.0.0.1:3011",
            "http://127.0.0.1:3000",
            "http://localhost:3000",
            "https://[::1]:3000",
            "http://0.0.0.0:3000",
            "http://example.com:3000",
            "http://172.15.0.1:3000",
            "http://172.32.0.1:3000",
            "http://8.8.8.8:3000",
            "https://user:pass@chat.example.com",
            "https://chat.example.com/api",
            "https://chat.example.com?token=secret",
            "https://chat.example.com#frag",
            "file:///tmp/test"
        };
        for (String input : rejected) {
            assertNull("Expected rejection for: " + input, LocalHostService.normalizeHealthUrl(input));
        }
    }

    @Test
    public void isValidHealthPayload_requiresEncryptedModularChatContract() {
        assertTrue(LocalHostService.isValidHealthPayload(
            "{\"ok\":true,\"name\":\"modularchat\",\"version\":2,\"encrypted\":true}"
        ));
        assertTrue(LocalHostService.isValidHealthPayload(
            "{ \"ok\" : true , \"name\" : \"modularchat\" , \"encrypted\" : true }"
        ));
        assertFalse(LocalHostService.isValidHealthPayload(null));
        assertFalse(LocalHostService.isValidHealthPayload(""));
        assertFalse(LocalHostService.isValidHealthPayload("{\"ok\":true,\"name\":\"other\",\"encrypted\":true}"));
        assertFalse(LocalHostService.isValidHealthPayload("{\"ok\":true,\"name\":\"modularchat\",\"encrypted\":false}"));
        assertFalse(LocalHostService.isValidHealthPayload("{\"ok\":false,\"name\":\"modularchat\",\"encrypted\":true}"));
    }

    @Test
    public void buildNotificationSpec_promotesInBackgroundAndDuringGenerationWithGenericText() {
        LocalHostService.NotificationSpec fg = LocalHostService.buildNotificationSpec("pc", true, false, false, false, false);
        assertFalse("Foreground idle should not promote status-bar chip", fg.promote);
        assertEquals("Chat", fg.title);
        assertEquals("Sessão ativa", fg.text);

        LocalHostService.NotificationSpec bgPc = LocalHostService.buildNotificationSpec("pc", true, false, true, false, false);
        assertTrue("Background active PC session should request Live Update promotion", bgPc.promote);
        assertEquals("PC", bgPc.shortChip);
        assertEquals("Conexão com o PC ativa", bgPc.text);

        LocalHostService.NotificationSpec bgPcEn = LocalHostService.buildNotificationSpec("pc", true, false, true, false, true);
        assertTrue(bgPcEn.promote);
        assertEquals("PC", bgPcEn.shortChip);
        assertEquals("PC connection active", bgPcEn.text);

        LocalHostService.NotificationSpec bgGen = LocalHostService.buildNotificationSpec("pc", true, true, true, false, false);
        assertTrue(bgGen.promote);
        assertEquals("Gerando", bgGen.shortChip);
        assertEquals("Mantendo resposta em segundo plano", bgGen.text);

        LocalHostService.NotificationSpec bgLocal = LocalHostService.buildNotificationSpec("local", false, false, true, false, false);
        assertTrue(bgLocal.promote);
        assertEquals("Ativo", bgLocal.shortChip);
        assertEquals("Sessão ativa no aparelho", bgLocal.text);

        LocalHostService.NotificationSpec expired = LocalHostService.buildNotificationSpec("pc", true, false, true, true, false);
        assertFalse("Expired idle background window must stop promoting", expired.promote);
    }

    @Test
    public void keepAliveWindowAndHeartbeatFreshness_enforceBatteryCapAndFreshnessWindow() {
        long start = 10_000L;
        assertFalse(LocalHostService.isKeepAliveWindowExpired(start, start + LocalHostService.IDLE_KEEPALIVE_MAX_MS - 1L, false));
        assertTrue(LocalHostService.isKeepAliveWindowExpired(start, start + LocalHostService.IDLE_KEEPALIVE_MAX_MS, false));

        assertFalse(LocalHostService.isKeepAliveWindowExpired(start, start + LocalHostService.IDLE_KEEPALIVE_MAX_MS + 60_000L, true));
        assertTrue(LocalHostService.isKeepAliveWindowExpired(start, start + LocalHostService.GENERATING_KEEPALIVE_MAX_MS, true));

        // WifiLock is held only during the initial 45-second hot-switch grace window (or while generating).
        assertTrue(LocalHostService.WIFI_LOCK_IDLE_GRACE_MS <= 60_000L);
        assertTrue(LocalHostService.IDLE_KEEPALIVE_MAX_MS <= 5L * 60L * 1000L);
        assertTrue(LocalHostService.shouldHoldWifiLock(start, start + 20_000L, false));
        assertFalse(LocalHostService.shouldHoldWifiLock(start, start + LocalHostService.WIFI_LOCK_IDLE_GRACE_MS, false));
        assertTrue(LocalHostService.shouldHoldWifiLock(start, start + LocalHostService.WIFI_LOCK_IDLE_GRACE_MS + 60_000L, true));
        assertFalse(LocalHostService.shouldHoldWifiLock(start, start + LocalHostService.GENERATING_KEEPALIVE_MAX_MS, true));

        // Adaptive heartbeat backs off from 30s -> 60s after 45s idle; stays 15s while generating.
        assertEquals(LocalHostService.HEARTBEAT_HOT_INTERVAL_MS,
            LocalHostService.nextHeartbeatDelayMs(start, start + 20_000L, false));
        assertEquals(LocalHostService.HEARTBEAT_WARM_INTERVAL_MS,
            LocalHostService.nextHeartbeatDelayMs(start, start + LocalHostService.WIFI_LOCK_IDLE_GRACE_MS, false));
        assertEquals(LocalHostService.HEARTBEAT_GENERATING_INTERVAL_MS,
            LocalHostService.nextHeartbeatDelayMs(start, start + LocalHostService.WIFI_LOCK_IDLE_GRACE_MS + 60_000L, true));

        assertTrue(LocalHostService.isPcHeartbeatFresh(50_000L, 50_000L + LocalHostService.PC_ALIVE_FRESHNESS_MS - 5_000L, 0));
        assertTrue(LocalHostService.isPcHeartbeatFresh(50_000L, 50_000L + LocalHostService.PC_ALIVE_FRESHNESS_MS, 0));
        assertFalse(LocalHostService.isPcHeartbeatFresh(50_000L, 50_000L + LocalHostService.PC_ALIVE_FRESHNESS_MS + 1L, 0));
        assertFalse(LocalHostService.isPcHeartbeatFresh(50_000L, 60_000L, 1));
        assertFalse(LocalHostService.isPcHeartbeatFresh(0L, 60_000L, 0));

        // Idle background expiry must park embedded local host (stopping llama-server/jobs while screen is off).
        assertTrue(LocalHostService.shouldRequestLocalStandbyOnExpiry(true, false, true));
        assertFalse(LocalHostService.shouldRequestLocalStandbyOnExpiry(true, true, true));
        assertFalse(LocalHostService.shouldRequestLocalStandbyOnExpiry(false, false, true));
        assertFalse(LocalHostService.shouldRequestLocalStandbyOnExpiry(true, false, false));
    }
}
