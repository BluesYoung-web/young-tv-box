package box.youngtv.host;

import com.google.gson.JsonArray;
import com.google.gson.JsonObject;

import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.Deque;
import java.util.List;

/** Bounded ring buffer of host output lines, served by GET /v1/logs. */
public final class LogStore {
    private static final int CAPACITY = 2000;
    private static final Deque<Entry> ENTRIES = new ArrayDeque<>();
    private static long nextSeq = 1;

    public static final class Entry {
        public final long seq;
        public final long timeMs;
        public final String message;

        Entry(long seq, long timeMs, String message) {
            this.seq = seq;
            this.timeMs = timeMs;
            this.message = message;
        }
    }

    private LogStore() {}

    public static void append(String message) {
        synchronized (ENTRIES) {
            ENTRIES.addLast(new Entry(nextSeq++, System.currentTimeMillis(), message));
            while (ENTRIES.size() > CAPACITY) ENTRIES.removeFirst();
        }
    }

    public static JsonObject since(long since, int maxLines) {
        List<Entry> selected = new ArrayList<>();
        long next;
        synchronized (ENTRIES) {
            for (Entry entry : ENTRIES) {
                if (entry.seq > since) selected.add(entry);
            }
            next = nextSeq;
        }
        if (selected.size() > maxLines) {
            selected = selected.subList(selected.size() - maxLines, selected.size());
        }
        JsonArray lines = new JsonArray();
        for (Entry entry : selected) {
            JsonObject line = new JsonObject();
            line.addProperty("seq", entry.seq);
            line.addProperty("timeMs", entry.timeMs);
            line.addProperty("message", entry.message);
            lines.add(line);
        }
        JsonObject out = new JsonObject();
        out.add("lines", lines);
        out.addProperty("next", next);
        return out;
    }
}
