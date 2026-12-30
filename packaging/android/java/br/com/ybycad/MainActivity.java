package br.com.ybycad;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.ActivityNotFoundException;
import android.content.ClipData;
import android.content.Intent;
import android.content.SharedPreferences;
import android.database.Cursor;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.provider.OpenableColumns;
import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyProperties;
import android.text.InputType;
import android.util.Base64;
import android.util.Log;
import android.view.View;
import android.view.WindowInsets;
import android.view.WindowManager;
import android.view.inputmethod.InputMethodManager;
import android.webkit.ConsoleMessage;
import android.webkit.JsPromptResult;
import android.webkit.JavascriptInterface;
import android.webkit.RenderProcessGoneDetail;
import android.webkit.ValueCallback;
import android.webkit.WebChromeClient;
import android.webkit.WebResourceRequest;
import android.webkit.WebResourceResponse;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.Toast;
import java.io.ByteArrayInputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.security.GeneralSecurityException;
import java.security.KeyStore;
import java.util.Collections;
import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.SecretKey;
import javax.crypto.spec.GCMParameterSpec;
import org.json.JSONObject;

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
    private static final int PICK = 3;
    /** Where the page reads a design file the person chose: `?uri=` names it. */
    private static final String CHOSEN_FILE = "/.arquivo";

    /** How secrets are kept: the key's name in Android's key store, the cipher, its nonce's bytes. */
    private static final String LOCK = "ybycad";
    private static final String CIPHER = "AES/GCM/NoPadding";
    private static final int NONCE = 12;

    /** A photo takes minutes, and stops with the screen: it stays on this long after a touch. */
    private static final long AWAKE_MS = 20 * 60 * 1000;

    private final Runnable sleep = () -> getWindow().clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
    private WebView web;
    private ValueCallback<Uri[]> chosen;
    /** The file being saved: written here first, then copied to where the person says. */
    private File waiting;
    private OutputStream writing;
    private String savedName = "";
    /** The page's question a design file is being chosen for; 0: none. */
    private int picking;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        waiting = new File(getCacheDir(), "salvar.tmp");
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_FULLSCREEN);
        // For packaging/android/testar.sh: only a computer the phone trusts (adb) can reach the page.
        if (getIntent().getBooleanExtra("teste", false)) WebView.setWebContentsDebuggingEnabled(true);
        show();
    }

    @Override
    public void onUserInteraction() {
        super.onUserInteraction();
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        getWindow().getDecorView().removeCallbacks(sleep);
        getWindow().getDecorView().postDelayed(sleep, AWAKE_MS);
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
        FrameLayout room = new FrameLayout(this);
        room.addView(web);
        if (Build.VERSION.SDK_INT >= 30) {
            // A full-screen window isn't made smaller for the keyboard: keep the page above it.
            room.setOnApplyWindowInsetsListener((view, insets) -> {
                view.setPadding(0, 0, 0, insets.getInsets(WindowInsets.Type.ime()).bottom);
                return insets;
            });
        }
        setContentView(room);
        web.requestFocus();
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
            if (path.equals(CHOSEN_FILE)) {
                return chosenFile(url.getQueryParameter("uri"));
            }
            try {
                InputStream in = getAssets().open("web" + path);
                return new WebResourceResponse(kind(path), null, in);
            } catch (IOException e) {
                Log.w(TAG, "missing " + path);
                return nothing();
            }
        }

        private WebResourceResponse nothing() {
            return new WebResourceResponse(
                    "text/plain", "utf-8", 404, "Not Found", Collections.<String, String>emptyMap(), new ByteArrayInputStream(new byte[0]));
        }

        private WebResourceResponse chosenFile(String uri) {
            try {
                InputStream in = getContentResolver().openInputStream(document(uri));
                if (in != null) {
                    return new WebResourceResponse(
                            "application/octet-stream", null, 200, "OK", Collections.singletonMap("Cache-Control", "no-store"), in);
                }
            } catch (IOException | RuntimeException e) {
                // A provider may answer with any unchecked exception.
                Log.w(TAG, "open", e);
            }
            return nothing();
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

        /** The page asks for the assistant's key: typed in a window of Android's own, as dots. */
        @Override
        public boolean onJsPrompt(WebView view, String url, String question, String given, JsPromptResult answer) {
            if (!HOST.equals(Uri.parse(url).getHost()) || isFinishing()) {
                answer.cancel();
                return true;
            }
            EditText box = new EditText(MainActivity.this);
            box.setSingleLine(true);
            box.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_PASSWORD);
            box.setImportantForAutofill(View.IMPORTANT_FOR_AUTOFILL_NO);
            FrameLayout room = new FrameLayout(MainActivity.this);
            int side = Math.round(20 * getResources().getDisplayMetrics().density);
            room.setPadding(side, 0, side, 0);
            room.addView(box);
            new AlertDialog.Builder(MainActivity.this)
                .setMessage(question)
                .setView(room)
                .setPositiveButton(android.R.string.ok, (window, which) -> answer.confirm(box.getText().toString()))
                .setNegativeButton(android.R.string.cancel, (window, which) -> answer.cancel())
                .setOnCancelListener(window -> answer.cancel())
                .show();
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
                savedName = clean(name);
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

        /** Ask where to save a design (`name`), or which one to open (null): `YbyDone(id, …)` answers. */
        @JavascriptInterface
        public void pick(int id, String name) {
            Intent ask = new Intent(name == null ? Intent.ACTION_OPEN_DOCUMENT : Intent.ACTION_CREATE_DOCUMENT);
            ask.addCategory(Intent.CATEGORY_OPENABLE);
            ask.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION | Intent.FLAG_GRANT_WRITE_URI_PERMISSION | Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION);
            if (name == null) {
                ask.setType("*/*");
            } else {
                ask.setType("application/octet-stream").putExtra(Intent.EXTRA_TITLE, clean(name));
            }
            runOnUiThread(() -> {
                if (picking != 0) {
                    done(picking, null, null, null);
                }
                picking = id;
                if (!start(ask, PICK)) {
                    picking = 0;
                    done(id, null, null, null);
                }
            });
        }

        /** Put what `begin` and `piece` gathered in the file `uri`: `YbyDone(id, …)` answers. */
        @JavascriptInterface
        public synchronized void store(int id, String uri) {
            File own = new File(getCacheDir(), "guardar-" + id + ".tmp");
            try {
                close();
                if (!waiting.renameTo(own)) {
                    throw new IOException("sem espaço no aparelho");
                }
            } catch (IOException e) {
                done(id, null, null, String.valueOf(e.getMessage()));
                return;
            }
            // Not here: the page waits for this call, and a folder may be on the internet.
            new Thread(() -> {
                try {
                    put(own, document(uri));
                    done(id, uri, "", null);
                } catch (IOException | RuntimeException e) {
                    Log.e(TAG, "store", e);
                    done(id, null, null, String.valueOf(e.getMessage()));
                }
                forget(own);
            }).start();
        }

        /** A kept secret (the assistant's key), or null. */
        @JavascriptInterface
        public String secret(String id) {
            String kept = secrets().getString(id, null);
            if (kept == null) {
                return null;
            }
            try {
                byte[] all = Base64.decode(kept, Base64.NO_WRAP);
                Cipher cipher = Cipher.getInstance(CIPHER);
                cipher.init(Cipher.DECRYPT_MODE, lock(), new GCMParameterSpec(128, all, 0, NONCE));
                return new String(cipher.doFinal(all, NONCE, all.length - NONCE), StandardCharsets.UTF_8);
            } catch (GeneralSecurityException | IOException | RuntimeException e) {
                // Only the kind of error: never what was being read.
                Log.e(TAG, "secret: " + e.getClass().getSimpleName());
                return null;
            }
        }

        /** Keep a secret, encrypted with a key that never leaves the phone's own key store. */
        @JavascriptInterface
        public boolean keepSecret(String id, String value) {
            try {
                Cipher cipher = Cipher.getInstance(CIPHER);
                cipher.init(Cipher.ENCRYPT_MODE, lock());
                byte[] nonce = cipher.getIV();
                byte[] text = cipher.doFinal(value.getBytes(StandardCharsets.UTF_8));
                if (nonce.length != NONCE) {
                    return false;
                }
                byte[] all = new byte[NONCE + text.length];
                System.arraycopy(nonce, 0, all, 0, NONCE);
                System.arraycopy(text, 0, all, NONCE, text.length);
                return secrets().edit().putString(id, Base64.encodeToString(all, Base64.NO_WRAP)).commit();
            } catch (GeneralSecurityException | IOException | RuntimeException e) {
                Log.e(TAG, "secret: " + e.getClass().getSimpleName());
                return false;
            }
        }

        @JavascriptInterface
        public boolean dropSecret(String id) {
            return secrets().edit().remove(id).commit();
        }

        private SharedPreferences secrets() {
            return getSharedPreferences("segredos", MODE_PRIVATE);
        }

        private synchronized SecretKey lock() throws GeneralSecurityException, IOException {
            KeyStore store = KeyStore.getInstance("AndroidKeyStore");
            store.load(null);
            SecretKey known = (SecretKey) store.getKey(LOCK, null);
            if (known != null) {
                return known;
            }
            KeyGenerator maker = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore");
            maker.init(new KeyGenParameterSpec.Builder(LOCK, KeyProperties.PURPOSE_ENCRYPT | KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .build());
            return maker.generateKey();
        }

        /** Show the keyboard for the text being written in the page. */
        @JavascriptInterface
        public void keyboard() {
            runOnUiThread(() -> {
                web.requestFocus();
                // The page tells the keyboard about its text a moment after this.
                web.postDelayed(() -> getSystemService(InputMethodManager.class).showSoftInput(web, 0), 100);
            });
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
        } else if (asked == PICK && picking != 0) {
            int id = picking;
            picking = 0;
            Uri file = result == RESULT_OK && data != null ? data.getData() : null;
            if (file == null) {
                done(id, null, null, null);
            } else {
                new Thread(() -> picked(id, file)).start();
            }
        }
    }

    /** Keep the right to the file for the next times the app opens, and tell the page its name. */
    private void picked(int id, Uri file) {
        int both = Intent.FLAG_GRANT_READ_URI_PERMISSION | Intent.FLAG_GRANT_WRITE_URI_PERMISSION;
        for (int right : new int[] {both, Intent.FLAG_GRANT_READ_URI_PERMISSION}) {
            try {
                getContentResolver().takePersistableUriPermission(file, right);
                break;
            } catch (SecurityException e) {
                Log.w(TAG, "the right to the file isn't kept: " + right);
            }
        }
        String name = null;
        try (Cursor c = getContentResolver().query(file, new String[] {OpenableColumns.DISPLAY_NAME}, null, null, null)) {
            if (c != null && c.moveToFirst()) {
                name = c.getString(0);
            }
        } catch (RuntimeException e) {
            Log.w(TAG, "name", e);
        }
        done(id, file.toString(), name == null ? file.getLastPathSegment() : name, null);
    }

    /** Answer the page. No file and no error: the person gave up. */
    private void done(int id, String uri, String name, String error) {
        String said = "YbyDone(" + id + "," + quote(uri) + "," + quote(name) + "," + quote(error) + ")";
        runOnUiThread(() -> web.evaluateJavascript(said, null));
    }

    private static String quote(String text) {
        return text == null ? "null" : JSONObject.quote(text);
    }

    private static String clean(String name) {
        return name.replaceAll("[\\\\/:*?\"<>|\\p{Cntrl}]", "_");
    }

    /** Only files a window of Android's gave: never the app's own. */
    private static Uri document(String uri) throws IOException {
        Uri file = uri == null ? Uri.EMPTY : Uri.parse(uri);
        if (!"content".equals(file.getScheme())) {
            throw new IOException("not a chosen file");
        }
        return file;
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
            try {
                put(waiting, to);
                tell("Arquivo salvo: " + savedName);
            } catch (IOException | SecurityException e) {
                Log.e(TAG, "save", e);
                tell("O arquivo não foi salvo: " + e.getMessage());
            }
        }
        forget(waiting);
    }

    private void put(File from, Uri to) throws IOException {
        // "wt" empties a file that was there: a shorter one must not keep its old end.
        try (InputStream in = new FileInputStream(from); OutputStream out = getContentResolver().openOutputStream(to, "wt")) {
            if (out == null) {
                throw new IOException("sem acesso ao arquivo");
            }
            byte[] some = new byte[1 << 16];
            for (int n = in.read(some); n >= 0; n = in.read(some)) {
                out.write(some, 0, n);
            }
        }
    }

    private static void forget(File copy) {
        if (!copy.delete()) {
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
