package io.github.mattiafelicepalermo.vpnconnect;

import android.app.PendingIntent;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.net.VpnService;
import android.os.Build;
import android.service.quicksettings.TileService;

/** Connects and disconnects from the phone's Quick Settings. */
public final class Tile extends TileService {
    static void refresh(Context c) { try { requestListeningState(c, new ComponentName(c, Tile.class)); } catch (RuntimeException ignored) {} }

    @Override public void onStartListening() {
        android.service.quicksettings.Tile t = getQsTile();
        if (t == null) return;
        State.Phase p = State.phase;
        t.setState(p == State.Phase.IDLE ? android.service.quicksettings.Tile.STATE_INACTIVE : android.service.quicksettings.Tile.STATE_ACTIVE);
        t.setLabel("VPN Connect");
        String sub = switch (p) { case IDLE -> "Off"; case CONNECTED -> "Connected"; case RECONNECTING -> "Reconnecting"; case SIGNIN -> "Sign in"; case ENDING -> "Disconnecting"; default -> "Connecting"; };
        if (Build.VERSION.SDK_INT >= 29) t.setSubtitle(sub);
        t.setContentDescription("VPN Connect, " + sub);
        t.updateTile();
    }
    @Override public void onClick() { if (isLocked()) unlockAndRun(this::press); else press(); }

    private void press() {
        State.Phase p = State.phase;
        if (p == State.Phase.SIGNIN && State.ask != null) { open(); return; }
        if (p != State.Phase.IDLE) { TunnelService.disconnect(this); return; }
        // The first connection needs the app: an address, and Android's permission
        if (Config.get(this).server() == null || VpnService.prepare(this) != null) { open(); return; }
        try { TunnelService.connect(this); } catch (IllegalStateException e) { open(); }
    }
    @SuppressWarnings("deprecation") @android.annotation.SuppressLint("StartActivityAndCollapseDeprecated")
    private void open() {
        Intent i = MainActivity.intent(this);
        if (Build.VERSION.SDK_INT >= 34) startActivityAndCollapse(PendingIntent.getActivity(this, 3, i, PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT));
        else startActivityAndCollapse(i);
    }
}
