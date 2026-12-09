package com.music.bitchord;

import android.app.Activity;
import android.content.Intent;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.widget.Button;
import android.widget.LinearLayout;
import android.widget.TextView;
import java.io.File;

/**
 * The BitChord Android shell: bundles the cross-compiled Rust party server
 * (bitchord-backend, aarch64/armv7) and the web player page. Start the
 * server, then the WebView points at it.
 */
public class MainActivity extends Activity {
    private Process server;
    private TextView status;
    private WebView web;

    @Override protected void onCreate(Bundle b) {
        super.onCreate(b);
        LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        status = new TextView(this);
        status.setPadding(24, 24, 24, 12);
        status.setText("BitChord server: stopped");
        root.addView(status);
        Button start = new Button(this);
        start.setText("Start Listen Together server");
        start.setOnClickListener(new android.view.View.OnClickListener() {
            @Override public void onClick(android.view.View v) { startServer(); }
        });
        root.addView(start);
        web = new WebView(this);
        WebSettings s = web.getSettings();
        s.setJavaScriptEnabled(true);
        root.addView(web, new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.MATCH_PARENT));
        setContentView(root);
        web.loadUrl("file:///android_asset/player.html");
    }

    private String abi() {
        return Build.SUPPORTED_ABIS.length > 0 ? Build.SUPPORTED_ABIS[0] : "";
    }

    private void startServer() {
        try {
            String abi = abi();
            String binary = "bitchord-backend-arm";
            if (!abi.contains("arm")) { status.setText("ABI " + abi + " has no bundled binary"); return; }
            File dir = getDir("bin", MODE_PRIVATE);
            File exe = new File(dir, binary);
            if (!exe.exists()) {
                try (java.io.InputStream in = getAssets().open(binary)) {
                    try (java.io.FileOutputStream out = new java.io.FileOutputStream(exe)) {
                        byte[] buf = new byte[8192];
                        int n;
                        while ((n = in.read(buf)) > 0) out.write(buf, 0, n);
                    }
                }
            }
            //noinspection ResultOfMethodCallIgnored
            exe.setExecutable(true);
            server = new ProcessBuilder(exe.getAbsolutePath(), "0.0.0.0:8000-ignored")
                    .redirectErrorStream(true)
                    .start();
            status.setText("BitChord server: http://localhost:8000");
            web.postDelayed(new Runnable() {
            @Override public void run() { web.loadUrl("http://localhost:8000"); }
        }, 400);
        } catch (Exception e) {
            status.setText("start failed: " + e);
        }
    }

    @Override protected void onDestroy() {
        if (server != null) server.destroy();
        super.onDestroy();
    }
}
