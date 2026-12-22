package android.os;

import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.Executors;
import java.util.concurrent.ScheduledExecutorService;
import java.util.concurrent.ScheduledFuture;
import java.util.concurrent.TimeUnit;

/** Handler stand-in: post/postDelayed run asynchronously on a daemon scheduler. */
public class Handler {
    private static final ScheduledExecutorService SCHEDULER = Executors.newSingleThreadScheduledExecutor(r -> {
        Thread t = new Thread(r, "android-handler");
        t.setDaemon(true);
        return t;
    });
    private final Map<Runnable, ScheduledFuture<?>> pending = new ConcurrentHashMap<>();
    private final Looper looper;
    private Callback callback;

    public interface Callback {
        boolean handleMessage(Message msg);
    }

    public Handler() {
        this(null);
    }

    public Handler(Looper looper) {
        this.looper = looper;
    }

    public Handler(Looper looper, Callback callback) {
        this.looper = looper;
        this.callback = callback;
    }

    public Looper getLooper() {
        return looper;
    }

    private static void runSafely(Runnable r) {
        try {
            r.run();
        } catch (Throwable t) {
            box.youngtv.host.LogStore.append("[handler] " + t);
        }
    }

    private boolean schedule(Runnable r, long delayMillis) {
        if (r == null) return false;
        ScheduledFuture<?> future = SCHEDULER.schedule(() -> {
            pending.remove(r);
            runSafely(r);
        }, Math.max(0, delayMillis), TimeUnit.MILLISECONDS);
        pending.put(r, future);
        return true;
    }

    public boolean post(Runnable r) {
        return schedule(r, 0);
    }

    public boolean postDelayed(Runnable r, long delayMillis) {
        return schedule(r, delayMillis);
    }

    public void removeCallbacks(Runnable r) {
        if (r == null) return;
        ScheduledFuture<?> future = pending.remove(r);
        if (future != null) future.cancel(false);
    }

    public void removeCallbacksAndMessages(Object token) {
        for (ScheduledFuture<?> future : pending.values()) future.cancel(false);
        pending.clear();
    }

    public void sendEmptyMessage(int what) {
        Message msg = new Message();
        msg.what = what;
        dispatch(msg);
    }

    public boolean sendMessage(Message msg) {
        dispatch(msg);
        return true;
    }

    public boolean sendMessageDelayed(Message msg, long delayMillis) {
        SCHEDULER.schedule(() -> dispatch(msg), Math.max(0, delayMillis), TimeUnit.MILLISECONDS);
        return true;
    }

    private void dispatch(Message msg) {
        if (callback != null && callback.handleMessage(msg)) return;
        if (msg != null && msg.callback != null) runSafely(msg.callback);
    }
}
