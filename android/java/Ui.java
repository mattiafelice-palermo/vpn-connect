package io.github.mattiafelicepalermo.vpnconnect;

import android.app.Activity;
import android.content.Context;
import android.content.res.ColorStateList;
import android.graphics.Canvas;
import android.graphics.LinearGradient;
import android.graphics.Paint;
import android.graphics.RadialGradient;
import android.graphics.Shader;
import android.graphics.Typeface;
import android.graphics.drawable.Drawable;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.RippleDrawable;
import android.os.Build;
import android.text.InputType;
import android.view.Gravity;
import android.view.View;
import android.view.WindowInsets;
import android.view.inputmethod.EditorInfo;
import android.widget.EditText;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.Switch;
import android.widget.TextView;

/** Colours and building blocks shared by the screens. */
final class Ui {
    static final int INK = 0xff171c20, MUTED = 0xff3b454c, PRI = 0xff00658e, DEEP = 0xff003f5a, BERRY = 0xff9a3a48, GREEN = 0xff0c6b38, WINE = 0xff8c1010;
    final Activity c;
    Ui(Activity c) { this.c = c; }

    int dp(float v) { return Math.round(v * c.getResources().getDisplayMetrics().density); }
    LinearLayout column() { LinearLayout l = new LinearLayout(c); l.setOrientation(LinearLayout.VERTICAL); return l; }
    LinearLayout row() { LinearLayout l = new LinearLayout(c); l.setGravity(Gravity.CENTER_VERTICAL); return l; }
    LinearLayout card() { LinearLayout l = column(); l.setBackground(round(0x9effffff, 26, 0xb3ffffff)); l.setPadding(dp(20), dp(10), dp(20), dp(10)); return l; }
    LinearLayout.LayoutParams lp(int w, int h, int l, int t, int r, int b) {
        LinearLayout.LayoutParams p = new LinearLayout.LayoutParams(w < 0 ? w : dp(w), h < 0 ? h : dp(h));
        p.setMargins(dp(l), dp(t), dp(r), dp(b));
        return p;
    }
    GradientDrawable round(int color, float radius, int edge) {
        GradientDrawable g = new GradientDrawable();
        g.setColor(color);
        g.setCornerRadius(dp(radius));
        if (edge != 0) g.setStroke(dp(1), edge);
        return g;
    }
    TextView text(String s, float size, int color, boolean strong) {
        TextView t = new TextView(c);
        t.setText(s);
        t.setTextSize(size);
        t.setTextColor(color);
        if (strong) t.setTypeface(Typeface.create("sans-serif-medium", Typeface.NORMAL));
        return t;
    }
    /** Two lines: what it is, and what it does or says. */
    LinearLayout words(TextView title, TextView sub) { LinearLayout l = column(); l.addView(title); l.addView(sub, lp(-1, -2, 0, 2, 0, 0)); return l; }
    TextView link(String s, View.OnClickListener go) {
        TextView t = text(s, 15, DEEP, true);
        t.setGravity(Gravity.CENTER);
        t.setMinHeight(dp(48));
        t.setPadding(dp(12), 0, dp(12), 0);
        press(t, 24);
        t.setOnClickListener(go);
        role(t);
        return t;
    }
    TextView button(String s, int color, View.OnClickListener go) {
        TextView t = text(s, 16, 0xffffffff, true);
        t.setGravity(Gravity.CENTER);
        t.setMinHeight(dp(52));
        paint(t, color);
        t.setOnClickListener(go);
        role(t);
        return t;
    }
    void paint(TextView b, int color) {
        if (Integer.valueOf(color).equals(b.getTag())) return;
        b.setTag(color);
        b.setBackground(new RippleDrawable(ColorStateList.valueOf(0x40ffffff), round(color, 26, 0), null));
    }
    /** A soft wave under the finger, for things without a background of their own. */
    void press(View v, float radius) { v.setBackground(new RippleDrawable(ColorStateList.valueOf(0x2600658e), null, round(0xffffffff, radius, 0))); }
    ImageView icon(int res, int color, String says, View.OnClickListener go) {
        ImageView i = new ImageView(c);
        i.setImageResource(res);
        i.setImageTintList(ColorStateList.valueOf(color));
        i.setScaleType(ImageView.ScaleType.CENTER);
        i.setContentDescription(says);
        if (go != null) { press(i, 24); i.setOnClickListener(go); role(i); }
        return i;
    }
    EditText address(Runnable go) {
        EditText e = new EditText(c);
        e.setHint("Server address, e.g. vpn.example.com");
        e.setTextSize(16);
        e.setTextColor(INK);
        e.setHintTextColor(0xff5a666e);
        e.setSingleLine(true);
        e.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_URI);
        e.setImeOptions(EditorInfo.IME_ACTION_GO);
        e.setMinHeight(dp(52));
        e.setPadding(dp(16), 0, dp(16), 0);
        e.setBackground(round(0xccffffff, 14, 0x3300658e));
        // A real keyboard reports both the press and the release of Enter
        e.setOnEditorActionListener((v, a, k) -> { if (k == null || k.getAction() == android.view.KeyEvent.ACTION_DOWN) go.run(); return true; });
        return e;
    }
    interface Flip { void to(boolean on); }
    /** The whole line switches, not only the small knob. */
    View toggle(String title, String sub, boolean on, Flip f) {
        LinearLayout l = row();
        l.setMinimumHeight(dp(64));
        l.setPadding(0, dp(8), 0, dp(8));
        l.addView(words(text(title, 16, INK, true), text(sub, 14, MUTED, false)), new LinearLayout.LayoutParams(0, -2, 1));
        Switch s = new Switch(c);
        s.setChecked(on);
        int[][] st = {{android.R.attr.state_checked}, {}};
        s.setThumbTintList(new ColorStateList(st, new int[] {PRI, 0xff6b7f89}));
        s.setTrackTintList(new ColorStateList(st, new int[] {0xff00658e, 0xff8fa3ad}));
        s.setClickable(false);
        s.setFocusable(false);
        s.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
        l.addView(s, lp(-2, -2, 12, 0, 0, 0));
        l.setOnClickListener(v -> { s.toggle(); f.to(s.isChecked()); });
        l.setFocusable(true);
        l.setAccessibilityDelegate(new View.AccessibilityDelegate() {
            @Override public void onInitializeAccessibilityNodeInfo(View h, android.view.accessibility.AccessibilityNodeInfo i) {
                super.onInitializeAccessibilityNodeInfo(h, i);
                i.setClassName("android.widget.Switch"); i.setCheckable(true); i.setChecked(s.isChecked());
                i.setContentDescription(title + ". " + sub);
            }
        });
        return l;
    }
    /** A line that opens or does something. */
    LinearLayout line(String title, TextView sub, View.OnClickListener go) {
        LinearLayout l = row();
        l.setMinimumHeight(dp(64));
        l.setPadding(0, dp(8), 0, dp(8));
        l.addView(words(text(title, 16, INK, true), sub), new LinearLayout.LayoutParams(0, -2, 1));
        ImageView i = icon(R.drawable.ic_next, MUTED, null, null);
        l.addView(i, lp(24, 24, 8, 0, 0, 0));
        l.setOnClickListener(go);
        role(l);
        return l;
    }
    static void role(View v) {
        v.setAccessibilityDelegate(new View.AccessibilityDelegate() {
            @Override public void onInitializeAccessibilityNodeInfo(View h, android.view.accessibility.AccessibilityNodeInfo i) { super.onInitializeAccessibilityNodeInfo(h, i); i.setClassName("android.widget.Button"); }
        });
    }
    /** Asks before something that cannot be undone, or for a choice; in the app's own look. */
    android.app.Dialog dialog(String title, String text, View more, String yes, int color, Runnable go) {
        android.app.Dialog d = new android.app.Dialog(c, android.R.style.Theme_Material_Light_Dialog_NoActionBar);
        LinearLayout l = column();
        l.setPadding(dp(24), dp(22), dp(24), dp(18));
        l.setBackground(round(0xfff3fafd, 26, 0xffffffff));
        l.addView(text(title, 20, INK, true));
        if (text != null) l.addView(text(text, 15, MUTED, false), lp(-1, -2, 0, 8, 0, 0));
        if (more != null) l.addView(more, lp(-1, -2, 0, 14, 0, 0));
        LinearLayout b = row();
        b.setGravity(Gravity.END);
        b.addView(link("Cancel", v -> d.dismiss()));
        if (yes != null) {
            TextView y = button(yes, color, v -> { d.dismiss(); go.run(); });
            y.setMinHeight(dp(48));
            y.setPadding(dp(22), 0, dp(22), 0);
            b.addView(y, lp(-2, -2, 8, 0, 0, 0));
        }
        l.addView(b, lp(-1, -2, 0, 18, 0, 0));
        d.setContentView(l);
        d.getWindow().setBackgroundDrawable(new android.graphics.drawable.ColorDrawable(0));
        d.getWindow().setLayout(Math.min(c.getResources().getDisplayMetrics().widthPixels - dp(40), dp(420)), -2);
        d.show();
        return d;
    }

    interface Edges { void set(int l, int t, int r, int b); }
    /** Draws behind the system's bars, and says how much room they and the keyboard need. */
    void edges(View root, Edges e) {
        if (Build.VERSION.SDK_INT >= 30) c.getWindow().setDecorFitsSystemWindows(false);
        else root.setSystemUiVisibility(View.SYSTEM_UI_FLAG_LAYOUT_STABLE | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION | View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR);
        root.setOnApplyWindowInsetsListener((v, in) -> {
            if (Build.VERSION.SDK_INT >= 30) {
                var x = in.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout() | WindowInsets.Type.ime());
                e.set(x.left, x.top, x.right, x.bottom);
            } else e.set(in.getSystemWindowInsetLeft(), in.getSystemWindowInsetTop(), in.getSystemWindowInsetRight(), in.getSystemWindowInsetBottom());
            return in;
        });
    }

    /** The Windows app's sky: blue from the top left, a warm light at the top right. */
    static final class Sky extends View {
        private final Paint blue = new Paint(), sun = new Paint();
        Sky(Context c) { super(c); }
        @Override protected void onSizeChanged(int w, int h, int ow, int oh) {
            blue.setShader(new LinearGradient(w * .4f, 0, w * .6f, h, new int[] {0xffcbe8f8, 0xffafdaee, 0xff9cc6db, 0xff98b6c5}, new float[] {0, .45f, .75f, 1}, Shader.TileMode.CLAMP));
            sun.setShader(new RadialGradient(w * .95f, 0, Math.max(w, h) * .55f, new int[] {0xf2ffebd3, 0x99fcead6, 0x00e6e9e6}, new float[] {0, .45f, 1}, Shader.TileMode.CLAMP));
        }
        @Override protected void onDraw(Canvas c) { c.drawPaint(blue); c.drawPaint(sun); }
    }
}
