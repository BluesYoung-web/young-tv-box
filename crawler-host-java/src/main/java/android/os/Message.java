package android.os;

public class Message {
    public int what;
    public int arg1;
    public int arg2;
    public Object obj;
    public Runnable callback;

    public static Message obtain() { return new Message(); }
}
