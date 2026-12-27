package br.com.ybycad;

import android.app.Activity;
import android.content.ActivityNotFoundException;
import android.content.ClipData;
import android.content.Intent;
import android.net.Uri;
import android.os.Bundle;
import android.util.Base64;
import android.util.Log;
import android.view.View;
import android.view.WindowManager;
import android.webkit.ConsoleMessage;
import android.webkit.JavascriptInterface;
import android.webkit.RenderProcessGoneDetail;
import android.webkit.ValueCallback;
import android.webkit.WebChromeClient;
import android.webkit.WebResourceRequest;
import android.webkit.WebResourceResponse;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.Toast;
import java.io.ByteArrayInputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.Collections;

/**
 * The browser version of YBY CAD in an app of its own: its files are in the APK (assets/web) and
 * this window shows them, so it opens without internet. Android's own windows open and save files.
 */
public final class MainActivity extends Activity {
    private static final String TAG = "YBYCAD";
    /** Kept by Google for apps' own files: no site is ever there. */
    private static final String HOST = "appassets.androidplatform.net";
    private static final int OPEN = 1;
    private static final int SAVE = 2;

    private WebView web;
    private ValueCallback<Uri[]> chosen;
    /** The file being saved: written here first, then copied to where the person says. */
    private File waiting;
    private OutputStream writing;
    private String savedName = "";

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        waiting = new File(getCacheDir(), "salvar.tmp");
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_FULLSCREEN);
        show();
    }

    private void show() {
        web = new WebView(this);
        web.setBackgroundColor(getColor(R.color.fundo));
        web.setOverScrollMode(View.OVER_SCROLL_NEVER);
        WebSettings s = web.getSettings();
        s.setJavaScriptEnabled(true);
        s.setDomStorageEnabled(true);
        s.setAllowFileAccess(false);
        s.setAllowContentAccess(false);
        s.setUseWideViewPort(true);
        s.setSupportZoom(false);
        s.setTextZoom(100);
        web.addJavascriptInterface(new Bridge(), "YbyAndroid");
        web.setWebViewClient(new Files());
        web.setWebChromeClient(new Windows());
        setContentView(web);
        web.loadUrl("https://" + HOST + "/index.html");
    }

    /** The app's files, from the APK. */
    private final class Files extends WebViewClient {
        @Override
        public WebResourceResponse shouldInterceptRequest(WebView view, WebResourceRequest request) {
            Uri url = request.getUrl();
            if (!HOST.equals(url.getHost())) {
                return null;
            }
            String path = url.getPath();
            path = path == null || path.equals("/") ? "/index.html" : path;
            try {
                InputStream in = getAssets().open("web" + path);
                return new WebResourceResponse(kind(path), null, in);
            } catch (IOException e) {
                Log.w(TAG, "missing " + path);
                return new WebResourceResponse(
                        "text/plain", "utf-8", 404, "Not Found", Collections.<String, String>emptyMap(), new ByteArrayInputStream(new byte[0]));
            }
        }

        @Override
        public boolean shouldOverrideUrlLoading(WebView view, WebResourceRequest request) {
            if (HOST.equals(request.getUrl().getHost())) {
                return false;
            }
            browse(request.getUrl());
            return true;
        }

        /** Android closed the page, mostly for lack of memory: open it again instead of closing. */
        @Override
        public boolean onRenderProcessGone(WebView view, RenderProcessGoneDetail detail) {
            Log.e(TAG, "the page was closed, crash=" + detail.didCrash());
            tell("O YBY CAD ficou sem memória e abriu de novo.");
            view.destroy();
            show();
            return true;
        }
    }

    private static String kind(String path) {
        String end = path.substring(path.lastIndexOf('.') + 1);
        switch (end) {
            case "html":
                return "text/html";
            case "js":
                return "text/javascript";
            case "css":
                return "text/css";
            case "wasm":
                return "application/wasm";
            case "json":
            case "webmanifest":
                return "application/json";
            case "svg":
                return "image/svg+xml";
            case "png":
                return "image/png";
            case "ttf":
            case "otf":
                return "font/" + end;
            case "txt":
                return "text/plain";
            default:
                return "application/octet-stream";
        }
    }

    private final class Windows extends WebChromeClient {
        @Override
        public boolean onShowFileChooser(WebView view, ValueCallback<Uri[]> callback, FileChooserParams params) {
            if (chosen != null) {
                chosen.onReceiveValue(null);
            }
            chosen = callback;
            // Android knows no type for .sc, .step and most CAD files: offer them all, the app checks.
            Intent ask = new Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*");
            ask.putExtra(Intent.EXTRA_ALLOW_MULTIPLE, params.getMode() == FileChooserParams.MODE_OPEN_MULTIPLE);
            if (!start(ask, OPEN)) {
                chosen = null;
                return false;
            }
            return true;
        }

        @Override
        public boolean onConsoleMessage(ConsoleMessage m) {
            Log.i(TAG, m.messageLevel() + " " + m.message());
            return true;
        }
    }

    /** What android.js calls. These run off the window's thread. */
    private final class Bridge {
        @JavascriptInterface
        public synchronized boolean begin(String name) {
            try {
                close();
                savedName = name.replaceAll("[\\\\/:*?\"<>|\\p{Cntrl}]", "_");
                writing = new FileOutputStream(waiting);
                return true;
            } catch (IOException e) {
                return failed(e.getMessage());
            }
        }

        @JavascriptInterface
        public synchronized boolean piece(String base64) {
            try {
                if (writing == null) {
                    return false;
                }
                writing.write(Base64.decode(base64, Base64.DEFAULT));
                return true;
            } catch (IOException | IllegalArgumentException e) {
                return failed(e.getMessage());
            }
        }

        @JavascriptInterface
        public synchronized void end() {
            try {
                close();
            } catch (IOException e) {
                failed(e.getMessage());
                return;
            }
            Intent ask = new Intent(Intent.ACTION_CREATE_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE);
            ask.setType("application/octet-stream").putExtra(Intent.EXTRA_TITLE, savedName);
            runOnUiThread(() -> start(ask, SAVE));
        }

        @JavascriptInterface
        public boolean failed(String why) {
            Log.e(TAG, "save: " + why);
            tell("O arquivo não foi salvo: " + why);
            return false;
        }

        @JavascriptInterface
        public void browse(String url) {
            MainActivity.this.browse(Uri.parse(url));
        }

        private void close() throws IOException {
            if (writing != null) {
                OutputStream was = writing;
                writing = null;
                was.close();
            }
        }
    }

    @Override
    protected void onActivityResult(int asked, int result, Intent data) {
        super.onActivityResult(asked, result, data);
        if (asked == OPEN && chosen != null) {
            chosen.onReceiveValue(result == RESULT_OK ? picked(data) : null);
            chosen = null;
        } else if (asked == SAVE) {
            Uri to = result == RESULT_OK && data != null ? data.getData() : null;
            new Thread(() -> copy(to)).start();
        }
    }

    private static Uri[] picked(Intent data) {
        if (data == null) {
            return null;
        }
        ClipData many = data.getClipData();
        if (many == null) {
            return data.getData() == null ? null : new Uri[] {data.getData()};
        }
        Uri[] all = new Uri[many.getItemCount()];
        for (int i = 0; i < all.length; i++) {
            all[i] = many.getItemAt(i).getUri();
        }
        return all;
    }

    private void copy(Uri to) {
        if (to != null) {
            // "wt" empties a file that was there: a shorter one must not keep its old end.
            try (InputStream in = new FileInputStream(waiting); OutputStream out = getContentResolver().openOutputStream(to, "wt")) {
                if (out == null) {
                    throw new IOException("sem acesso ao arquivo");
                }
                byte[] some = new byte[1 << 16];
                for (int n = in.read(some); n >= 0; n = in.read(some)) {
                    out.write(some, 0, n);
                }
                tell("Arquivo salvo: " + savedName);
            } catch (IOException | SecurityException e) {
                Log.e(TAG, "save", e);
                tell("O arquivo não foi salvo: " + e.getMessage());
            }
        }
        if (!waiting.delete()) {
            Log.w(TAG, "the saved copy stays in the cache");
        }
    }

    private void browse(Uri url) {
        if ("https".equals(url.getScheme())) {
            runOnUiThread(() -> start(new Intent(Intent.ACTION_VIEW, url).addCategory(Intent.CATEGORY_BROWSABLE), 0));
        }
    }

    private boolean start(Intent what, int asked) {
        try {
            if (asked == 0) {
                startActivity(what);
            } else {
                startActivityForResult(what, asked);
            }
            return true;
        } catch (ActivityNotFoundException e) {
            tell("Este aparelho não tem um aplicativo para isso.");
            return false;
        }
    }

    private void tell(String what) {
        runOnUiThread(() -> Toast.makeText(this, what, Toast.LENGTH_LONG).show());
    }

    /** Back leaves the app open behind, as Home does: closing it would lose what isn't saved. */
    @Override
    public void onBackPressed() {
        moveTaskToBack(true);
    }

    @Override
    protected void onDestroy() {
        web.destroy();
        super.onDestroy();
    }
}
