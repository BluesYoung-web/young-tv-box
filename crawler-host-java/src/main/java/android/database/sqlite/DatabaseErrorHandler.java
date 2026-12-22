package android.database.sqlite;

public interface DatabaseErrorHandler {
    void onCorruption(SQLiteDatabase dbObj);
}
