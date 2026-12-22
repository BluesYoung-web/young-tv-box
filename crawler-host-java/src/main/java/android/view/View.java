package android.view;

public class View {
    public void setVisibility(int v) {}
    public int getVisibility() { return 0; }
    public void post(Runnable r) { r.run(); }
    public void setOnClickListener(Object l) {}
}
