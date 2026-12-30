package io.github.mattiafelicepalermo.vpnconnect;

import android.app.Service;
import android.content.Intent;
import android.os.Bundle;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import android.os.Messenger;
import android.view.View;

/** Tries a saved sign-in without showing anything. */
public final class SignInService extends Service {
    private WebSignIn page;
    private boolean claimed;

    @Override public IBinder onBind(Intent i) {
        return new Messenger(new Handler(Looper.getMainLooper(), m -> { start(m.getData()); return true; })).getBinder();
    }
    private void start(Bundle b) {
        b.setClassLoader(getClassLoader());
        Messenger to = b.getParcelable("to");
        int id = b.getInt("id");
        if (page != null) return;
        if (!claimed && !WebSignIn.claim(b.getInt("account"))) { WebSignIn.tell(to, id, WebSignIn.RESTART, ""); return; }
        claimed = true;
        try {
            page = new WebSignIn(this, b, () -> {});
            // A page without a size lays nothing out, and some then wait forever
            float d = getResources().getDisplayMetrics().density;
            int w = (int) (412 * d), h = (int) (860 * d);
            page.web.measure(View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY));
            page.web.layout(0, 0, w, h);
        } catch (RuntimeException e) { WebSignIn.tell(to, id, WebSignIn.FAILED, "Android's web page component is missing or being updated. Try again in a minute."); }
    }
    @Override public void onDestroy() {
        if (page != null) page.close();
        if (claimed) WebSignIn.release(); else android.os.Process.killProcess(android.os.Process.myPid());
        super.onDestroy();
    }
}
