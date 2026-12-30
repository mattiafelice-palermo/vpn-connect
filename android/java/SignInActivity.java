package io.github.mattiafelicepalermo.vpnconnect;

import android.app.Activity;
import android.graphics.drawable.GradientDrawable;
import android.os.Bundle;
import android.os.Messenger;
import android.view.Gravity;
import android.view.View;
import android.view.animation.PathInterpolator;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.ProgressBar;
import android.widget.TextView;

/** The organisation's sign-in page, on a sheet over the app. */
public final class SignInActivity extends Activity implements WebSignIn.Watcher {
    private WebSignIn page;
    private LinearLayout sheet;
    private TextView where;
    private ProgressBar bar;
    private boolean claimed;

    @Override protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        Bundle b = getIntent().getExtras();
        if (b == null || saved != null) { finish(); return; } // a sign-in cannot be continued after its process ended
        if (!WebSignIn.claim(b.getInt("account"))) { WebSignIn.tell(b.getParcelable("to"), b.getInt("id"), WebSignIn.RESTART, ""); finish(); return; }
        claimed = true;
        Ui ui = new Ui(this);
        FrameLayout root = new FrameLayout(this);
        View shade = new View(this);
        shade.setBackgroundColor(0x4000283c);
        root.addView(shade, new FrameLayout.LayoutParams(-1, -1));
        sheet = ui.column();
        GradientDrawable top = new GradientDrawable();
        float r = ui.dp(26);
        top.setColor(0xfff6fbfd);
        top.setCornerRadii(new float[] {r, r, r, r, 0, 0, 0, 0});
        sheet.setBackground(top);
        sheet.setClipToOutline(true);
        LinearLayout head = ui.row();
        head.setPadding(ui.dp(20), 0, ui.dp(8), 0);
        where = ui.text("Sign in", 16, Ui.INK, true);
        where.setSingleLine(true);
        head.addView(where, new LinearLayout.LayoutParams(0, -2, 1));
        head.addView(ui.link("Cancel", v -> cancel()));
        sheet.addView(head);
        bar = new ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal);
        bar.setProgressTintList(android.content.res.ColorStateList.valueOf(Ui.PRI));
        sheet.addView(bar, ui.lp(-1, 3, 0, 0, 0, 0));
        FrameLayout.LayoutParams l = new FrameLayout.LayoutParams(-1, -1);
        root.addView(sheet, l);
        ui.edges(root, (le, t, ri, bo) -> { l.topMargin = t + ui.dp(10); sheet.setLayoutParams(l); sheet.setPadding(le, 0, ri, bo); });
        setContentView(root);
        try { page = new WebSignIn(this, b, this); }
        catch (RuntimeException e) { WebSignIn.tell(b.getParcelable("to"), b.getInt("id"), WebSignIn.FAILED, "Android's web page component is missing or being updated. Try again in a minute."); finish(); return; }
        sheet.addView(page.web, new LinearLayout.LayoutParams(-1, 0, 1));
        shade.setAlpha(0);
        shade.animate().alpha(1).setDuration(300);
        sheet.setTranslationY(getResources().getDisplayMetrics().heightPixels);
        sheet.animate().translationY(0).setDuration(320).setInterpolator(new PathInterpolator(.2f, 0, 0, 1));
        shadeView = shade;
    }
    private View shadeView;

    @Override public void host(String h) { where.setText(h); }
    @Override public void progress(int p) { bar.setProgress(p, true); bar.setVisibility(p < 100 ? View.VISIBLE : View.INVISIBLE); }
    @Override public void over() {
        setResult(RESULT_OK);
        shadeView.animate().alpha(0).setDuration(220);
        sheet.animate().translationY(sheet.getHeight()).setDuration(240).withEndAction(() -> { finish(); overridePendingTransition(0, 0); });
    }
    private void cancel() { if (page != null) page.end(WebSignIn.CANCELLED, ""); else finish(); }
    @SuppressWarnings("deprecation") @Override public void onBackPressed() { if (page != null && page.web.canGoBack()) page.web.goBack(); else cancel(); }
    @Override protected void onStop() { android.webkit.CookieManager.getInstance().flush(); super.onStop(); }
    @Override protected void onDestroy() {
        if (page != null) { sheet.removeView(page.web); page.close(); }
        if (claimed) WebSignIn.release(); else android.os.Process.killProcess(android.os.Process.myPid());
        super.onDestroy();
    }
}
