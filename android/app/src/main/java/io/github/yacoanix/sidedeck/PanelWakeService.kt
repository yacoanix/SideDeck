package io.github.yacoanix.sidedeck

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ServiceInfo
import android.net.wifi.WifiManager
import android.os.BatteryManager
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.PowerManager
import android.util.Log

/**
 * Wi-Fi mode, screen off with the panel in front: waits for the PC to be locked and unlocked and turns the
 * screen on. Over USB the PC does that itself through adb; over Wi-Fi only the tablet can.
 *
 * It runs only from the screen going off until the panel or the user is back. It starts no activity: the
 * panel's is still on top under the lock screen, and it is asked ([onUnlocked]) to remove a swipe lock.
 * On the charger it runs for as long as needed; on battery it stops after [ListenPolicy.BATTERY_LIMIT_MS].
 */
class PanelWakeService : Service() {
    private val handler = Handler(Looper.getMainLooper())
    private var channel: PowerChannel? = null
    private var worker: Thread? = null
    private var cpuLock: PowerManager.WakeLock? = null
    private var wifiLock: WifiManager.WifiLock? = null
    private val giveUp = Runnable { finish() }

    private val receiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            when (intent.action) {
                Intent.ACTION_POWER_CONNECTED -> applyPower(plugged = true)
                Intent.ACTION_POWER_DISCONNECTED -> applyPower(plugged = false)
                // Unlocked, by the user or by us: whatever is in front now stays there.
                Intent.ACTION_USER_PRESENT -> handler.postDelayed(giveUp, UNLOCKED_GRACE_MS)
            }
        }
    }
    private var receiving = false

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        instance = this
        // Required of every foreground service start, even one that is about to stop.
        val foreground = goForeground()
        val pc = Prefs(this).wifi
        if (!foreground || !wanted || pc == null) {
            finish()
        } else if (worker == null) {
            listen(pc, lockSeen = intent?.getBooleanExtra(EXTRA_LOCKED, false) == true)
        }
        return START_NOT_STICKY
    }

    private fun goForeground(): Boolean = try {
        val manager = getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(
            NotificationChannel(CHANNEL, getString(R.string.wake_channel), NotificationManager.IMPORTANCE_LOW),
        )
        val open = PendingIntent.getActivity(
            this,
            0,
            Intent(this, MainActivity::class.java),
            PendingIntent.FLAG_IMMUTABLE,
        )
        val notification = Notification.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_stat_panel)
            .setContentTitle(getString(R.string.wake_notification))
            .setContentIntent(open)
            .setOngoing(true)
            .build()
        if (Build.VERSION.SDK_INT >= 29) {
            startForeground(NOTIFICATION, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE)
        } else {
            startForeground(NOTIFICATION, notification)
        }
        true
    } catch (e: RuntimeException) {
        Log.w(TAG, "not allowed to wait in the foreground", e)
        false // the panel simply is not woken
    }

    private fun listen(pc: PairedPc, lockSeen: Boolean) {
        Log.i(TAG, "listening to the PC, locked=$lockSeen")
        cpuLock = getSystemService(PowerManager::class.java)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "sidedeck:listen")
            .apply {
                setReferenceCounted(false)
                acquire()
            }
        val filter = IntentFilter().apply {
            addAction(Intent.ACTION_POWER_CONNECTED)
            addAction(Intent.ACTION_POWER_DISCONNECTED)
            addAction(Intent.ACTION_USER_PRESENT)
        }
        // Exported, as USER_PRESENT comes from the system UI, which is not the system's own user id. All three
        // are protected broadcasts: no app can send them.
        if (Build.VERSION.SDK_INT >= 33) {
            registerReceiver(receiver, filter, Context.RECEIVER_EXPORTED)
        } else {
            registerReceiver(receiver, filter)
        }
        receiving = true
        val battery = registerReceiver(null, IntentFilter(Intent.ACTION_BATTERY_CHANGED))
        applyPower(plugged = (battery?.getIntExtra(BatteryManager.EXTRA_PLUGGED, 0) ?: 0) != 0)

        val decider = WakeDecider(lockSeen)
        worker = Thread({
            val backoff = Backoff()
            while (!Thread.currentThread().isInterrupted) {
                val connection = PowerChannel(pc)
                // The main thread closes it; one published after the stop is closed at once.
                val me = Thread.currentThread()
                handler.post { if (worker === me) channel = connection else connection.close() }
                val end = connection.run { locked ->
                    backoff.reset()
                    Log.i(TAG, "PC locked=$locked")
                    if (decider.onPower(locked)) handler.post(::wakeScreen)
                }
                Log.i(TAG, "connection ended: $end")
                if (end == PowerChannel.End.REFUSED) {
                    handler.post(giveUp)
                    break
                }
                try {
                    Thread.sleep(backoff.next())
                } catch (_: InterruptedException) {
                    break
                }
            }
        }, "sidedeck-power").also(Thread::start)
    }

    /** On the charger: no limit and Wi-Fi at full power. On battery: the limit counts from now. */
    private fun applyPower(plugged: Boolean) {
        handler.removeCallbacks(giveUp)
        ListenPolicy.limitMs(plugged)?.let { handler.postDelayed(giveUp, it) }
        if (plugged && wifiLock == null) {
            @Suppress("DEPRECATION") // still the way to keep Wi-Fi out of power save before Android 14
            val lock = (applicationContext.getSystemService(WIFI_SERVICE) as WifiManager)
                .createWifiLock(WifiManager.WIFI_MODE_FULL_HIGH_PERF, "sidedeck:listen")
            lock.setReferenceCounted(false)
            lock.acquire()
            wifiLock = lock
        } else if (!plugged) {
            wifiLock?.release()
            wifiLock = null
        }
    }

    private fun wakeScreen() {
        if (worker == null) return
        Log.i(TAG, "PC unlocked: turning the screen on")
        // Deprecated, and still the one way to light the screen from a service (TURN_SCREEN_ON on Android 14+).
        @Suppress("DEPRECATION")
        getSystemService(PowerManager::class.java)
            .newWakeLock(
                PowerManager.SCREEN_BRIGHT_WAKE_LOCK or
                    PowerManager.ACQUIRE_CAUSES_WAKEUP or
                    PowerManager.ON_AFTER_RELEASE,
                "sidedeck:wake",
            )
            .acquire(SCREEN_ON_MS)
        onUnlocked?.run()
    }

    private fun finish() {
        release()
        stopForeground(STOP_FOREGROUND_REMOVE)
        stopSelf()
        forget()
    }

    private fun forget() {
        if (instance === this) {
            instance = null
            wanted = false
        }
    }

    private fun release() {
        handler.removeCallbacks(giveUp)
        worker?.interrupt()
        worker = null
        channel?.close()
        channel = null
        if (receiving) unregisterReceiver(receiver)
        receiving = false
        cpuLock?.release()
        cpuLock = null
        wifiLock?.release()
        wifiLock = null
    }

    override fun onDestroy() {
        release()
        forget()
        super.onDestroy()
    }

    companion object {
        private const val TAG = "SideDeckWake"
        private const val CHANNEL = "wake"
        private const val NOTIFICATION = 1
        private const val EXTRA_LOCKED = "locked"
        private const val SCREEN_ON_MS = 10_000L
        private const val UNLOCKED_GRACE_MS = 1_000L

        // All three are only touched on the main thread.
        private var instance: PanelWakeService? = null
        private var wanted = false

        /** Set by the panel's activity: the screen is being turned on. */
        var onUnlocked: Runnable? = null

        val isRunning: Boolean get() = wanted

        /** Starts listening; [pcLocked] is what the panel last heard. False when Android refuses. */
        fun start(context: Context, pcLocked: Boolean): Boolean {
            wanted = true
            return try {
                context.startForegroundService(
                    Intent(context, PanelWakeService::class.java).putExtra(EXTRA_LOCKED, pcLocked),
                )
                true
            } catch (e: RuntimeException) {
                Log.w(TAG, "the service could not be started", e)
                wanted = false
                false
            }
        }

        /**
         * Stops listening. A start still on its way is left to arrive and stop itself: stopping it first
         * would crash, as it must become a foreground service.
         */
        fun stop() {
            wanted = false
            instance?.finish()
        }
    }
}
