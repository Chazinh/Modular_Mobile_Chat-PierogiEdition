package io.github.modularchat.pierogiedition;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.net.wifi.WifiManager;
import android.os.Binder;
import android.os.Build;
import android.os.IBinder;
import android.os.SystemClock;
import androidx.core.app.NotificationCompat;
import java.io.ByteArrayOutputStream;
import java.io.InputStream;
import java.net.HttpURLConnection;
import java.net.URI;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import java.util.Locale;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.Executors;
import java.util.concurrent.ScheduledExecutorService;
import java.util.concurrent.ScheduledFuture;
import java.util.concurrent.TimeUnit;

/**
 * Foreground service owning the embedded loopback host and keeping the active session
 * recognized by Android while the app is in background (promoted ongoing / Live Update
 * on Android 16+, immediate silent FGS on Android 12-15, plus bounded Wi-Fi + /api/health
 * keep-alive for paired PC connections).
 */
public class LocalHostService extends Service {
    private static final String LEGACY_CHANNEL = "mc_local_host";
    static final String CHANNEL = "mc_active_session";
    private static final int NOTIFICATION_ID = 3011;
    static final long HEARTBEAT_HOT_INTERVAL_MS = 30_000L;
    static final long HEARTBEAT_WARM_INTERVAL_MS = 60_000L;
    static final long HEARTBEAT_GENERATING_INTERVAL_MS = 15_000L;
    static final long WIFI_LOCK_IDLE_GRACE_MS = 45_000L;
    static final long IDLE_KEEPALIVE_MAX_MS = 5L * 60L * 1000L;
    static final long GENERATING_KEEPALIVE_MAX_MS = 30L * 60L * 1000L;
    static final long PC_ALIVE_FRESHNESS_MS = 75_000L;
    private static final int HEARTBEAT_TIMEOUT_MS = 4_000;
    private static final int HEALTH_MAX_BYTES = 1024;

    private CompletableFuture<Void> ready;
    private final HostBinder binder = new HostBinder();
    private final Object stateLock = new Object();
    private final ScheduledExecutorService keepAliveExecutor = Executors.newSingleThreadScheduledExecutor(r -> {
        Thread thread = new Thread(r, "mc-bg-keepalive");
        thread.setDaemon(true);
        return thread;
    });

    private WifiManager.WifiLock wifiLock;
    private ScheduledFuture<?> heartbeatTask;

    private String connectionKind = "local";
    private String pcHealthUrl = null;
    private boolean generating = false;
    private boolean inBackground = false;
    private boolean keepAliveExpired = false;
    private long backgroundSinceMs = 0L;
    private long lastBackgroundDurationMs = 0L;
    private long lastHeartbeatOkMs = 0L;
    private int consecutiveHeartbeatFailures = 0;
    private String lastNotificationSignature = "";

    public final class HostBinder extends Binder {
        public CompletableFuture<Void> ready() { return ready; }
        public LocalHostService service() { return LocalHostService.this; }
    }

    static final class NotificationSpec {
        final String title;
        final String text;
        final String shortChip;
        final boolean promote;

        NotificationSpec(String title, String text, String shortChip, boolean promote) {
            this.title = title;
            this.text = text;
            this.shortChip = shortChip;
            this.promote = promote;
        }

        String signature() {
            return title + "|" + text + "|" + shortChip + "|" + promote;
        }
    }

    static final class BackgroundSnapshot {
        final boolean inBackground;
        final boolean pcAlive;
        final long lastHeartbeatAgeMs;
        final long backgroundDurationMs;
        final boolean keepAliveExpired;
        final boolean promotedCapable;

        BackgroundSnapshot(boolean inBackground, boolean pcAlive, long lastHeartbeatAgeMs,
                           long backgroundDurationMs, boolean keepAliveExpired, boolean promotedCapable) {
            this.inBackground = inBackground;
            this.pcAlive = pcAlive;
            this.lastHeartbeatAgeMs = lastHeartbeatAgeMs;
            this.backgroundDurationMs = backgroundDurationMs;
            this.keepAliveExpired = keepAliveExpired;
            this.promotedCapable = promotedCapable;
        }
    }

    /** Pure decision logic for notification promotion & privacy-safe labels (unit-tested on JVM). */
    static NotificationSpec buildNotificationSpec(String kind, boolean hasPc, boolean generating,
                                                  boolean inBackground, boolean keepAliveExpired,
                                                  boolean english) {
        String title = "Chat";
        boolean pc = "pc".equals(kind) && hasPc;
        boolean activePromotion = (inBackground && !keepAliveExpired) || generating;
        if (generating) {
            return new NotificationSpec(
                title,
                english ? "Keeping reply active in background" : "Mantendo resposta em segundo plano",
                english ? "Active" : "Gerando",
                activePromotion
            );
        }
        if (inBackground && !keepAliveExpired) {
            if (pc) {
                return new NotificationSpec(
                    title,
                    english ? "PC connection active" : "Conexão com o PC ativa",
                    "PC",
                    true
                );
            }
            return new NotificationSpec(
                title,
                english ? "Active session on device" : "Sessão ativa no aparelho",
                english ? "Active" : "Ativo",
                true
            );
        }
        return new NotificationSpec(
            title,
            english ? "Session active" : "Sessão ativa",
            english ? "Active" : "Ativo",
            false
        );
    }

    static boolean isKeepAliveWindowExpired(long backgroundSinceMs, long nowMs, boolean generating) {
        if (backgroundSinceMs <= 0L || nowMs < backgroundSinceMs) return false;
        long limit = generating ? GENERATING_KEEPALIVE_MAX_MS : IDLE_KEEPALIVE_MAX_MS;
        return (nowMs - backgroundSinceMs) >= limit;
    }

    /** Hold low-latency WifiLock only while generating or during the initial 2-minute hot-switch grace window. */
    static boolean shouldHoldWifiLock(long backgroundSinceMs, long nowMs, boolean generating) {
        if (generating) return !isKeepAliveWindowExpired(backgroundSinceMs, nowMs, true);
        if (backgroundSinceMs <= 0L || nowMs < backgroundSinceMs) return true;
        return (nowMs - backgroundSinceMs) < WIFI_LOCK_IDLE_GRACE_MS;
    }

    /** Adaptive heartbeat cadence: 15s generating, 20s hot switch (<=2m), 45s warm background (2-10m). */
    static long nextHeartbeatDelayMs(long backgroundSinceMs, long nowMs, boolean generating) {
        if (generating) return HEARTBEAT_GENERATING_INTERVAL_MS;
        if (backgroundSinceMs <= 0L || nowMs < backgroundSinceMs) return HEARTBEAT_HOT_INTERVAL_MS;
        return (nowMs - backgroundSinceMs) < WIFI_LOCK_IDLE_GRACE_MS
            ? HEARTBEAT_HOT_INTERVAL_MS
            : HEARTBEAT_WARM_INTERVAL_MS;
    }

    static boolean shouldRequestLocalStandbyOnExpiry(boolean inBackground, boolean generating, boolean keepAliveExpired) {
        return inBackground && !generating && keepAliveExpired;
    }

    static boolean isPcHeartbeatFresh(long lastHeartbeatOkMs, long nowMs, int consecutiveFailures) {
        return lastHeartbeatOkMs > 0L
            && consecutiveFailures == 0
            && nowMs >= lastHeartbeatOkMs
            && (nowMs - lastHeartbeatOkMs) <= PC_ALIVE_FRESHNESS_MS;
    }

    /**
     * Validates a PC origin and returns its public /api/health URL (no credentials, no paths,
     * no redirects). Public HTTP and loopback origins are rejected.
     */
    static String normalizeHealthUrl(String rawServer) {
        if (rawServer == null) return null;
        String trimmed = rawServer.trim();
        if (trimmed.isEmpty()) return null;
        try {
            URI uri = URI.create(trimmed);
            String scheme = uri.getScheme() == null ? "" : uri.getScheme().toLowerCase(Locale.ROOT);
            if (!"http".equals(scheme) && !"https".equals(scheme)) return null;
            if (uri.getRawUserInfo() != null || uri.getRawQuery() != null || uri.getRawFragment() != null) return null;
            String path = uri.getRawPath();
            if (path != null && !path.isEmpty() && !"/".equals(path)) return null;
            String host = uri.getHost();
            if (host == null || host.isEmpty()) return null;
            String bareHost = host.startsWith("[") && host.endsWith("]")
                ? host.substring(1, host.length() - 1)
                : host;
            String lowerHost = bareHost.toLowerCase(Locale.ROOT);
            if ("localhost".equals(lowerHost) || "::1".equals(lowerHost) || "0:0:0:0:0:0:0:1".equals(lowerHost)
                || "0.0.0.0".equals(lowerHost) || "::".equals(lowerHost)
                || lowerHost.startsWith("127.") || lowerHost.startsWith("::ffff:127.")) {
                return null;
            }
            if ("http".equals(scheme) && !isPrivateLanHost(lowerHost)) return null;
            int port = uri.getPort();
            String authority = port > 0 ? (bareHost.contains(":") ? "[" + bareHost + "]:" + port : bareHost + ":" + port)
                : (bareHost.contains(":") ? "[" + bareHost + "]" : bareHost);
            return scheme + "://" + authority + "/api/health";
        } catch (IllegalArgumentException ignored) {
            return null;
        }
    }

    static boolean isPrivateLanHost(String host) {
        if (host.endsWith(".local")) return host.length() > 6 && !host.startsWith(".");
        String[] parts = host.split("\\.", -1);
        if (parts.length != 4) return false;
        int[] octets = new int[4];
        for (int i = 0; i < 4; i++) {
            if (parts[i].isEmpty() || parts[i].length() > 3) return false;
            try {
                octets[i] = Integer.parseInt(parts[i]);
            } catch (NumberFormatException ignored) {
                return false;
            }
            if (octets[i] < 0 || octets[i] > 255) return false;
        }
        return octets[0] == 10
            || (octets[0] == 192 && octets[1] == 168)
            || (octets[0] == 172 && octets[1] >= 16 && octets[1] <= 31);
    }

    static boolean isValidHealthPayload(String body) {
        if (body == null || body.isEmpty()) return false;
        String compact = body.replaceAll("\\s+", "");
        return compact.contains("\"ok\":true")
            && compact.contains("\"name\":\"modularchat\"")
            && compact.contains("\"encrypted\":true");
    }

    @Override public void onCreate() {
        super.onCreate();
        ensureNotificationChannel();
        Notification initial = buildNotification(currentNotificationSpec());
        if (Build.VERSION.SDK_INT >= 34) {
            startForeground(NOTIFICATION_ID, initial, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE);
        } else {
            startForeground(NOTIFICATION_ID, initial);
        }
        ready = NativeHost.get().start(this);
    }

    private void ensureNotificationChannel() {
        if (Build.VERSION.SDK_INT < 26) return;
        NotificationManager manager = getSystemService(NotificationManager.class);
        if (manager == null) return;
        NotificationChannel channel = new NotificationChannel(
            CHANNEL,
            LanguagePlugin.text(this, "Conexão ativa", "Active connection"),
            NotificationManager.IMPORTANCE_DEFAULT
        );
        channel.setSound(null, null);
        channel.enableVibration(false);
        channel.enableLights(false);
        channel.setLockscreenVisibility(Notification.VISIBILITY_SECRET);
        channel.setShowBadge(false);
        manager.createNotificationChannel(channel);
        try {
            manager.deleteNotificationChannel(LEGACY_CHANNEL);
        } catch (RuntimeException ignored) {}
    }

    private NotificationSpec currentNotificationSpec() {
        boolean english = "en".equals(getSharedPreferences("modularchat_language", Context.MODE_PRIVATE)
            .getString("language", "pt-BR"));
        synchronized (stateLock) {
            return buildNotificationSpec(
                connectionKind,
                pcHealthUrl != null,
                generating,
                inBackground,
                keepAliveExpired,
                english
            );
        }
    }

    private Notification buildNotification(NotificationSpec spec) {
        Intent launch = new Intent(this, MainActivity.class);
        launch.addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP | Intent.FLAG_ACTIVITY_CLEAR_TOP);
        PendingIntent open = PendingIntent.getActivity(
            this, 0, launch, PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE
        );
        NotificationCompat.Builder builder = new NotificationCompat.Builder(this, CHANNEL)
            .setSmallIcon(android.R.drawable.stat_notify_sync_noanim)
            .setContentTitle(spec.title)
            .setContentText(spec.text)
            .setCategory(NotificationCompat.CATEGORY_SERVICE)
            .setVisibility(NotificationCompat.VISIBILITY_SECRET)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setSilent(true)
            .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
            .setContentIntent(open);
        if (spec.promote) {
            builder.setRequestPromotedOngoing(true);
            if (spec.shortChip != null && !spec.shortChip.isEmpty()) {
                builder.setShortCriticalText(spec.shortChip);
            }
        } else {
            builder.setRequestPromotedOngoing(false);
        }
        lastNotificationSignature = spec.signature();
        return builder.build();
    }

    private void refreshNotificationIfChanged() {
        NotificationSpec spec = currentNotificationSpec();
        if (spec.signature().equals(lastNotificationSignature)) return;
        NotificationManager manager = getSystemService(NotificationManager.class);
        if (manager == null) return;
        try {
            manager.notify(NOTIFICATION_ID, buildNotification(spec));
        } catch (RuntimeException ignored) {}
    }

    public void updateSessionState(String kind, String server, boolean isGenerating) {
        String normalizedKind = "pc".equals(kind) ? "pc" : "local";
        String normalizedUrl = "pc".equals(normalizedKind) ? normalizeHealthUrl(server) : null;
        synchronized (stateLock) {
            boolean urlChanged = (pcHealthUrl == null ? normalizedUrl != null : !pcHealthUrl.equals(normalizedUrl));
            connectionKind = normalizedKind;
            pcHealthUrl = normalizedUrl;
            generating = isGenerating;
            if (urlChanged) {
                lastHeartbeatOkMs = 0L;
                consecutiveHeartbeatFailures = 0;
            }
            if (!"pc".equals(normalizedKind) || normalizedUrl == null) {
                stopHeartbeatLocked();
                releaseWifiLockLocked();
                if (inBackground && !keepAliveExpired) {
                    scheduleLocalIdleExpiryLocked(SystemClock.elapsedRealtime());
                }
            } else if (inBackground && !keepAliveExpired) {
                startBackgroundKeepAliveLocked();
            }
        }
        refreshNotificationIfChanged();
    }

    public void setAppInBackground(boolean background) {
        long now = SystemClock.elapsedRealtime();
        synchronized (stateLock) {
            if (inBackground == background) return;
            inBackground = background;
            if (background) {
                backgroundSinceMs = now;
                keepAliveExpired = false;
                if ("pc".equals(connectionKind) && pcHealthUrl != null) {
                    // Mark PC reachable at the moment we enter background from an active PC session.
                    if (lastHeartbeatOkMs == 0L) lastHeartbeatOkMs = now;
                    consecutiveHeartbeatFailures = 0;
                    startBackgroundKeepAliveLocked();
                } else {
                    // Local host mode never acquires WifiLock or runs network pings; schedule only
                    // a single idle expiry check so the promoted chip demotes cleanly when forgotten.
                    releaseWifiLockLocked();
                    scheduleLocalIdleExpiryLocked(now);
                }
            } else {
                lastBackgroundDurationMs = backgroundSinceMs > 0L ? Math.max(0L, now - backgroundSinceMs) : 0L;
                backgroundSinceMs = 0L;
                keepAliveExpired = false;
                stopHeartbeatLocked();
                releaseWifiLockLocked();
            }
        }
        refreshNotificationIfChanged();
    }

    public BackgroundSnapshot snapshotBackgroundState() {
        long now = SystemClock.elapsedRealtime();
        boolean promotedCapable = false;
        if (Build.VERSION.SDK_INT >= 36) {
            NotificationManager manager = getSystemService(NotificationManager.class);
            if (manager != null) {
                try { promotedCapable = manager.canPostPromotedNotifications(); } catch (RuntimeException ignored) {}
            }
        }
        synchronized (stateLock) {
            boolean fresh = "pc".equals(connectionKind) && pcHealthUrl != null
                && isPcHeartbeatFresh(lastHeartbeatOkMs, now, consecutiveHeartbeatFailures);
            long ageMs = lastHeartbeatOkMs > 0L && now >= lastHeartbeatOkMs ? (now - lastHeartbeatOkMs) : -1L;
            long durationMs = inBackground && backgroundSinceMs > 0L
                ? Math.max(0L, now - backgroundSinceMs)
                : lastBackgroundDurationMs;
            return new BackgroundSnapshot(inBackground, fresh, ageMs, durationMs, keepAliveExpired, promotedCapable);
        }
    }

    private void startBackgroundKeepAliveLocked() {
        long now = SystemClock.elapsedRealtime();
        if (shouldHoldWifiLock(backgroundSinceMs, now, generating)) {
            acquireWifiLockLocked();
        } else {
            releaseWifiLockLocked();
        }
        if (heartbeatTask != null && !heartbeatTask.isCancelled() && !heartbeatTask.isDone()) return;
        scheduleNextHeartbeatLocked(nextHeartbeatDelayMs(backgroundSinceMs, now, generating));
    }

    private void scheduleNextHeartbeatLocked(long delayMs) {
        if (keepAliveExecutor.isShutdown()) return;
        heartbeatTask = keepAliveExecutor.schedule(this::runHeartbeatTick, delayMs, TimeUnit.MILLISECONDS);
    }

    private void scheduleLocalIdleExpiryLocked(long now) {
        stopHeartbeatLocked();
        if (keepAliveExecutor.isShutdown()) return;
        long limit = generating ? GENERATING_KEEPALIVE_MAX_MS : IDLE_KEEPALIVE_MAX_MS;
        long elapsed = backgroundSinceMs > 0L && now >= backgroundSinceMs ? (now - backgroundSinceMs) : 0L;
        long remaining = Math.max(1_000L, limit - elapsed);
        heartbeatTask = keepAliveExecutor.schedule(this::runLocalIdleExpiry, remaining, TimeUnit.MILLISECONDS);
    }

    private void runLocalIdleExpiry() {
        boolean demoted = false;
        boolean shouldStandby = false;
        long now = SystemClock.elapsedRealtime();
        synchronized (stateLock) {
            heartbeatTask = null;
            if (!inBackground || "pc".equals(connectionKind)) return;
            if (isKeepAliveWindowExpired(backgroundSinceMs, now, generating)) {
                keepAliveExpired = true;
                demoted = true;
                shouldStandby = shouldRequestLocalStandbyOnExpiry(inBackground, generating, keepAliveExpired);
            } else {
                scheduleLocalIdleExpiryLocked(now);
            }
        }
        if (shouldStandby) requestLocalStandby();
        if (demoted) refreshNotificationIfChanged();
    }

    private void stopHeartbeatLocked() {
        if (heartbeatTask != null) {
            heartbeatTask.cancel(false);
            heartbeatTask = null;
        }
    }

    private void acquireWifiLockLocked() {
        try {
            if (wifiLock == null) {
                WifiManager wifi = (WifiManager) getApplicationContext().getSystemService(Context.WIFI_SERVICE);
                if (wifi == null) return;
                int mode = Build.VERSION.SDK_INT >= 29
                    ? WifiManager.WIFI_MODE_FULL_LOW_LATENCY
                    : WifiManager.WIFI_MODE_FULL_HIGH_PERF;
                wifiLock = wifi.createWifiLock(mode, "ModularChat:BackgroundKeepAlive");
                wifiLock.setReferenceCounted(false);
            }
            if (!wifiLock.isHeld()) wifiLock.acquire();
        } catch (RuntimeException ignored) {}
    }

    private void releaseWifiLockLocked() {
        try {
            if (wifiLock != null && wifiLock.isHeld()) wifiLock.release();
        } catch (RuntimeException ignored) {}
    }

    private void runHeartbeatTick() {
        String url;
        boolean shouldStandby = false;
        long now = SystemClock.elapsedRealtime();
        synchronized (stateLock) {
            heartbeatTask = null;
            if (!inBackground || !"pc".equals(connectionKind) || pcHealthUrl == null) {
                releaseWifiLockLocked();
                return;
            }
            if (isKeepAliveWindowExpired(backgroundSinceMs, now, generating)) {
                keepAliveExpired = true;
                releaseWifiLockLocked();
                shouldStandby = shouldRequestLocalStandbyOnExpiry(inBackground, generating, keepAliveExpired);
                url = null;
            } else {
                if (shouldHoldWifiLock(backgroundSinceMs, now, generating)) {
                    acquireWifiLockLocked();
                } else {
                    releaseWifiLockLocked();
                }
                url = pcHealthUrl;
            }
        }
        if (url == null) {
            if (shouldStandby) requestLocalStandby();
            refreshNotificationIfChanged();
            return;
        }
        boolean ok = probePcHealth(url);
        long completedAt = SystemClock.elapsedRealtime();
        synchronized (stateLock) {
            if (!url.equals(pcHealthUrl)) return;
            if (ok) {
                lastHeartbeatOkMs = completedAt;
                consecutiveHeartbeatFailures = 0;
            } else {
                consecutiveHeartbeatFailures++;
            }
            if (inBackground && !keepAliveExpired && "pc".equals(connectionKind) && url.equals(pcHealthUrl)) {
                if (!shouldHoldWifiLock(backgroundSinceMs, completedAt, generating)) {
                    releaseWifiLockLocked();
                }
                scheduleNextHeartbeatLocked(nextHeartbeatDelayMs(backgroundSinceMs, completedAt, generating));
            }
        }
    }

    /**
     * Places the embedded loopback host into standby after the idle background window expires so
     * local GGUF/llama-server processes and memory jobs never burn CPU while the screen is off.
     */
    private void requestLocalStandby() {
        HttpURLConnection conn = null;
        byte[] tokenBytes = null;
        try {
            tokenBytes = NativeHostToken.get(this);
            if (tokenBytes == null || tokenBytes.length == 0) return;
            String auth = "Bearer " + new String(tokenBytes, StandardCharsets.UTF_8);
            conn = (HttpURLConnection) new URL(NativeHost.BASE_URL + "/api/local/standby").openConnection();
            conn.setRequestMethod("POST");
            conn.setConnectTimeout(3_000);
            conn.setReadTimeout(3_000);
            conn.setInstanceFollowRedirects(false);
            conn.setUseCaches(false);
            conn.setRequestProperty("Authorization", auth);
            conn.setRequestProperty("Content-Length", "0");
            conn.getResponseCode();
        } catch (Exception ignored) {
            // Best-effort battery guard: if the loopback host is not running yet, there is nothing to park.
        } finally {
            if (tokenBytes != null) java.util.Arrays.fill(tokenBytes, (byte) 0);
            if (conn != null) conn.disconnect();
        }
    }

    private static boolean probePcHealth(String healthUrl) {
        HttpURLConnection conn = null;
        try {
            conn = (HttpURLConnection) new URL(healthUrl).openConnection();
            conn.setRequestMethod("GET");
            conn.setConnectTimeout(HEARTBEAT_TIMEOUT_MS);
            conn.setReadTimeout(HEARTBEAT_TIMEOUT_MS);
            conn.setInstanceFollowRedirects(false);
            conn.setUseCaches(false);
            conn.setRequestProperty("Cache-Control", "no-store");
            conn.setRequestProperty("Connection", "keep-alive");
            if (conn.getResponseCode() != HttpURLConnection.HTTP_OK) return false;
            try (InputStream in = conn.getInputStream()) {
                ByteArrayOutputStream out = new ByteArrayOutputStream();
                byte[] buf = new byte[256];
                int read;
                while ((read = in.read(buf)) > 0) {
                    int remaining = HEALTH_MAX_BYTES - out.size();
                    if (remaining <= 0) break;
                    out.write(buf, 0, Math.min(read, remaining));
                }
                return isValidHealthPayload(out.toString(StandardCharsets.UTF_8.name()));
            }
        } catch (Exception ignored) {
            return false;
        } finally {
            if (conn != null) conn.disconnect();
        }
    }

    private void teardownKeepAlive() {
        synchronized (stateLock) {
            stopHeartbeatLocked();
            releaseWifiLockLocked();
        }
        keepAliveExecutor.shutdownNow();
    }

    @Override public int onStartCommand(Intent intent, int flags, int startId) { return START_NOT_STICKY; }
    @Override public IBinder onBind(Intent intent) { return binder; }

    @Override public void onTimeout(int startId, int fgsType) {
        teardownKeepAlive();
        NativeHost.get().stop();
        stopSelf(startId);
    }

    @Override public void onTaskRemoved(Intent rootIntent) {
        teardownKeepAlive();
        NativeHost.get().stop();
        stopSelf();
        super.onTaskRemoved(rootIntent);
    }

    @Override public void onDestroy() {
        teardownKeepAlive();
        NativeHost.get().stop();
        stopForeground(true);
        super.onDestroy();
    }
}
