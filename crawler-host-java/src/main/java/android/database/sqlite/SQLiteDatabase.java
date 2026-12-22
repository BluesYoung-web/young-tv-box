package android.database.sqlite;

import android.content.ContentValues;
import android.database.Cursor;

/** No-op SQLite stand-in: spiders open the TVBox tv.db and tolerate empty results. */
public class SQLiteDatabase extends SQLiteClosable {
    public static final int OPEN_READWRITE = 0;
    public static final int OPEN_READONLY = 1;
    public static final int CREATE_IF_NECESSARY = 0x10000000;
    public static final int NO_LOCALIZED_COLLATORS = 0x10;
    public static final int CONFLICT_REPLACE = 5;
    public static final int CONFLICT_IGNORE = 4;

    public interface CursorFactory {
        Cursor newCursor(SQLiteDatabase db, SQLiteCursorDriver masterQuery,
                         String editTable, SQLiteQuery query);
    }

    public static SQLiteDatabase openDatabase(String path, CursorFactory factory, int flags) {
        return new SQLiteDatabase();
    }

    public static SQLiteDatabase openOrCreateDatabase(String path, CursorFactory factory) {
        return new SQLiteDatabase();
    }

    public static SQLiteDatabase openOrCreateDatabase(java.io.File file, CursorFactory factory) {
        return new SQLiteDatabase();
    }

    public static SQLiteDatabase openDatabase(String path, CursorFactory factory, int flags, DatabaseErrorHandler errorHandler) {
        return new SQLiteDatabase();
    }

    public Cursor rawQuery(String sql, String[] selectionArgs) {
        return new EmptyCursor();
    }

    public Cursor query(String table, String[] columns, String selection, String[] selectionArgs,
                        String groupBy, String having, String orderBy) {
        return new EmptyCursor();
    }

    public Cursor query(String table, String[] columns, String selection, String[] selectionArgs,
                        String groupBy, String having, String orderBy, String limit) {
        return new EmptyCursor();
    }

    public void execSQL(String sql) {}
    public void execSQL(String sql, Object[] bindArgs) {}

    public long insert(String table, String nullColumnHack, ContentValues values) {
        return -1;
    }

    public long insertOrThrow(String table, String nullColumnHack, ContentValues values) {
        return -1;
    }

    public long insertWithOnConflict(String table, String nullColumnHack, ContentValues values, int conflictAlgorithm) {
        return -1;
    }

    public int update(String table, ContentValues values, String whereClause, String[] whereArgs) {
        return 0;
    }

    public int delete(String table, String whereClause, String[] whereArgs) {
        return 0;
    }

    public void beginTransaction() {}
    public void endTransaction() {}
    public void setTransactionSuccessful() {}
    public boolean isOpen() { return true; }
    public String getPath() { return ""; }
}
