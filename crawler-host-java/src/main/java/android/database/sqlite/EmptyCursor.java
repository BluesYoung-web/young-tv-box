package android.database.sqlite;

import android.database.Cursor;

final class EmptyCursor implements Cursor {
    @Override public int getCount() { return 0; }
    @Override public int getPosition() { return -1; }
    @Override public boolean move(int offset) { return false; }
    @Override public boolean moveToPosition(int position) { return false; }
    @Override public boolean moveToFirst() { return false; }
    @Override public boolean moveToLast() { return false; }
    @Override public boolean moveToNext() { return false; }
    @Override public boolean moveToPrevious() { return false; }
    @Override public boolean isFirst() { return false; }
    @Override public boolean isLast() { return false; }
    @Override public boolean isBeforeFirst() { return true; }
    @Override public boolean isAfterLast() { return true; }
    @Override public int getColumnIndex(String columnName) { return -1; }
    @Override public int getColumnIndexOrThrow(String columnName) { return -1; }
    @Override public String getColumnName(int columnIndex) { return ""; }
    @Override public String[] getColumnNames() { return new String[0]; }
    @Override public int getColumnCount() { return 0; }
    @Override public String getString(int columnIndex) { return ""; }
    @Override public short getShort(int columnIndex) { return 0; }
    @Override public int getInt(int columnIndex) { return 0; }
    @Override public long getLong(int columnIndex) { return 0L; }
    @Override public float getFloat(int columnIndex) { return 0f; }
    @Override public double getDouble(int columnIndex) { return 0d; }
    @Override public byte[] getBlob(int columnIndex) { return null; }
    @Override public boolean isNull(int columnIndex) { return true; }
    @Override public boolean isClosed() { return false; }
    @Override public void close() {}
}
