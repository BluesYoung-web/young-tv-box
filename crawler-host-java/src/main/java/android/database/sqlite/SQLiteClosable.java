package android.database.sqlite;

public abstract class SQLiteClosable {
    public void acquireReference() {}
    public void releaseReference() {}
    public void releaseReferenceFromContainer() {}
    public void close() {}
}
