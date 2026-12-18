package com.fussraider.openunleashed;

import android.app.Activity;
import android.content.Intent;
import android.net.Uri;
import android.net.nsd.NsdManager;
import android.net.nsd.NsdServiceInfo;
import android.os.Build;
import android.os.Bundle;
import android.os.ParcelFileDescriptor;
import android.os.StatFs;
import android.provider.DocumentsContract;
import android.util.Log;

import org.libsdl.app.SDLActivity;

import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.ArrayList;
import java.util.Locale;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.Future;
import java.util.concurrent.atomic.AtomicLong;

/**
 * PLATFORM GLUE (the private Android build, packaging/android/README.md). SDL's activity (its Java classes are compiled from the SDL
 * source the native library is built from, build.sh) with the jobs SDL has no hook for:
 *
 * - the intent's extras as the game's environment (args = the command line, enh = NFS_ENH, env = "K=V K=V"), set before the native
 *   code starts;
 * - the first-start setup screen (crates/open-unleashed/src/setup/): the system's file / folder picker (Storage Access Framework) and
 *   the NsdManager announcement of the network receiver. The screen itself is drawn by the game's own renderer; it reaches this class
 *   through SDL's custom messages (SDL_SendAndroidMessage, commands from 0x8000, onUnhandledMessage) and gets the answers through
 *   the two native methods below, which carry integers only (a picked file's descriptor, progress, a code).
 *
 * Everything else is SDL's: the window and its immersive full screen, the screen kept on, the fingers, the keys and the on-screen
 * keyboard, the pads, the lifecycle; the game's entry is SDL_main of libopen_unleashed_android.so (crates/open-unleashed/src/android.rs).
 */
public class UnleashedActivity extends SDLActivity {
    private static final String TAG = "OpenUnleashedJ";

    private static final int MSG_PICK_FILE = 0x8001;
    private static final int MSG_PICK_DIR = 0x8002;
    private static final int MSG_NSD_START = 0x8004;
    private static final int MSG_NSD_STOP = 0x8005;
    private static final int REQ_FILE = 0x5001;
    private static final int REQ_DIR = 0x5002;
    /** nfs_transfer::wire::PROTOCOL_VERSION */
    private static final int PROTOCOL_VERSION = 1;
    private static final String SERVICE_TYPE = "_openunleashed._tcp.";

    /** nativePicked kinds (setup/android.rs) */
    private static final int PICK_CANCELLED = 0;
    private static final int PICK_FILE = 1;
    private static final int PICK_FOLDER = 2;
    private static final int PICK_NO_SPACE = 3;
    private static final int PICK_FAILED = 4;
    private static final int PICK_PROGRESS = 5;

    private NsdManager.RegistrationListener nsdListener;
    private volatile boolean treeCopyRunning;
    /** files of a picked folder copied at once */
    private static final int COPY_THREADS = 4;

    /** a picked file's descriptor (or progress, a code) to the setup screen */
    public static native void nativePicked(int kind, int value);

    /** the NsdManager's answer to the announcement: 1 registered, 0 failed */
    public static native void nativeNsd(int ok);

    private static void setenv(String k, String v) {
        try {
            android.system.Os.setenv(k, v, true);
            Log.i(TAG, "env " + k + "=" + v);
        } catch (Exception e) {
            Log.w(TAG, "setenv " + k + ": " + e);
        }
    }

    /** A local build (signed with the debug key), not the published one: only there other programs may hand switches to the game. */
    private boolean debugBuild() {
        return (getApplicationInfo().flags & android.content.pm.ApplicationInfo.FLAG_DEBUGGABLE) != 0;
    }

    /** The switches of a scripted run (run.sh, bench.sh): debug builds only, any app may start an exported activity. */
    private void applyIntent(Intent i) {
        if (i == null || !debugBuild()) {
            return;
        }
        String args = i.getStringExtra("args");
        if (args != null) {
            setenv("NFS_ARGS", args);
        }
        String enh = i.getStringExtra("enh");
        if (enh != null) {
            setenv("NFS_ENH", enh);
        }
        String env = i.getStringExtra("env");
        if (env != null) {
            for (String kv : env.trim().split("\\s+")) {
                int eq = kv.indexOf('=');
                if (eq > 0) {
                    setenv(kv.substring(0, eq), kv.substring(eq + 1));
                }
            }
        }
    }

    /** Whether a real picker answers the intent. Android TV answers it with a stub of its own (the package
     *  com.android.tv.frameworkpackagestubs, which only shows "no app"): no picker there, the buttons stay hidden. */
    private boolean resolves(Intent i) {
        try {
            android.content.ComponentName c = i.resolveActivity(getPackageManager());
            if (c == null) {
                return false;
            }
            if (c.getPackageName().startsWith("com.android.tv.frameworkpackagestubs")) {
                Log.i(TAG, "no document picker on this device (" + c.flattenToShortString() + ")");
                return false;
            }
            return true;
        } catch (Exception e) {
            return false;
        }
    }

    private Intent fileIntent() {
        Intent i = new Intent(Intent.ACTION_OPEN_DOCUMENT);
        i.addCategory(Intent.CATEGORY_OPENABLE);
        i.setType("*/*");
        return i;
    }

    /** What the setup screen needs to know before the native code starts (setup/mod.rs). */
    private void setupEnvironment() {
        String name = null;
        try {
            name = android.provider.Settings.Global.getString(getContentResolver(), "device_name");
        } catch (Exception e) {
            // not readable: the model name
        }
        if (name == null || name.trim().isEmpty()) {
            name = Build.MODEL;
        }
        setenv("NFS_DEVICE_NAME", name.trim());
        setenv("NFS_LOCALE", Locale.getDefault().toLanguageTag());
        File ext = getExternalFilesDir(null);
        if (ext != null) {
            setenv("NFS_SETUP_TMP", new File(ext, "import_tmp").getAbsolutePath());
        }
        // "remove animations" (animator duration scale 0, in the developer options / accessibility): the setup screen then moves nothing
        try {
            float scale = android.provider.Settings.Global.getFloat(getContentResolver(), android.provider.Settings.Global.ANIMATOR_DURATION_SCALE, 1.0f);
            setenv("NFS_SETUP_ANIM", scale <= 0.0f ? "0" : "1");
        } catch (Exception e) {
            // unreadable: animate
        }
        // many TVs have no picker at all: the buttons are shown only for an intent that something answers
        setenv("NFS_SETUP_PICK_FILE", resolves(fileIntent()) ? "1" : "0");
        setenv("NFS_SETUP_PICK_DIR", resolves(new Intent(Intent.ACTION_OPEN_DOCUMENT_TREE)) ? "1" : "0");
        unpackEnhanced();
    }

    /**
     * The port's own files (enhanced/: the enhancements' front-end layouts, the open font) travel in the APK's assets, not with the
     * game data: a copy installed by the setup screen has none. Unpacked into the app's files dir once per installed APK (its
     * update time), and named by NFS5_REMASTER_DIR (settings.rs `enhanced_subdir`).
     */
    private void unpackEnhanced() {
        File dir = new File(getFilesDir(), "enhanced");
        File mark = new File(dir, ".apk");
        String stamp;
        try {
            stamp = String.valueOf(getPackageManager().getPackageInfo(getPackageName(), 0).lastUpdateTime);
        } catch (Exception e) {
            stamp = "?";
        }
        try {
            if (!stamp.equals(readSmall(mark))) {
                deleteTree(dir);
                copyAssets("enhanced", dir);
                try (OutputStream o = new FileOutputStream(mark)) {
                    o.write(stamp.getBytes("UTF-8"));
                }
                Log.i(TAG, "enhanced/ unpacked from the APK");
            }
            setenv("NFS5_REMASTER_DIR", dir.getAbsolutePath());
        } catch (Exception e) {
            Log.w(TAG, "enhanced/ not unpacked: " + e);
        }
    }

    private static String readSmall(File f) {
        try (InputStream in = new java.io.FileInputStream(f)) {
            byte[] b = new byte[64];
            int n = in.read(b);
            return n <= 0 ? "" : new String(b, 0, n, "UTF-8");
        } catch (Exception e) {
            return "";
        }
    }

    private static void deleteTree(File f) {
        File[] kids = f.listFiles();
        if (kids != null) {
            for (File k : kids) {
                deleteTree(k);
            }
        }
        f.delete();
    }

    private void copyAssets(String from, File to) throws java.io.IOException {
        String[] kids = getAssets().list(from);
        if (kids == null || kids.length == 0) {
            // a file (an asset folder always lists something)
            to.getParentFile().mkdirs();
            try (InputStream in = getAssets().open(from); OutputStream o = new FileOutputStream(to)) {
                byte[] b = new byte[65536];
                for (int n; (n = in.read(b)) > 0; ) {
                    o.write(b, 0, n);
                }
            }
            return;
        }
        to.mkdirs();
        for (String k : kids) {
            copyAssets(from + "/" + k, new File(to, k));
        }
    }

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        // before SDL's onCreate, which loads the libraries; SDL_main starts once the surface is there
        if (debugBuild()) {
            // the frame times in the log (perf_log.rs), which bench.sh reads
            setenv("NFS_PERF_LOG", "5");
        }
        applyIntent(getIntent());
        setupEnvironment();
        super.onCreate(savedInstanceState);
    }

    /** SDL itself, then the game (whose SDL_main SDL runs: the last library of the list). */
    @Override
    protected String[] getLibraries() {
        return new String[] {"SDL3", "open_unleashed_android"};
    }

    // ------------------------------------------------------------------------------------------------------------------
    // the setup screen's requests
    // ------------------------------------------------------------------------------------------------------------------

    @Override
    protected boolean onUnhandledMessage(int command, Object param) {
        switch (command) {
            case MSG_PICK_FILE:
                try {
                    startActivityForResult(fileIntent(), REQ_FILE);
                } catch (Exception e) {
                    Log.w(TAG, "file picker: " + e);
                    nativePicked(PICK_FAILED, 3);
                }
                return true;
            case MSG_PICK_DIR:
                try {
                    startActivityForResult(new Intent(Intent.ACTION_OPEN_DOCUMENT_TREE), REQ_DIR);
                } catch (Exception e) {
                    Log.w(TAG, "folder picker: " + e);
                    nativePicked(PICK_FAILED, 3);
                }
                return true;
            case MSG_NSD_START:
                startNsd(param instanceof Integer ? (Integer) param : 0);
                return true;
            case MSG_NSD_STOP:
                stopNsd();
                return true;
            default:
                return super.onUnhandledMessage(command, param);
        }
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (requestCode != REQ_FILE && requestCode != REQ_DIR) {
            return;
        }
        Uri uri = (resultCode == Activity.RESULT_OK && data != null) ? data.getData() : null;
        if (uri == null) {
            nativePicked(PICK_CANCELLED, 0);
            return;
        }
        if (requestCode == REQ_FILE) {
            try {
                ParcelFileDescriptor pfd = getContentResolver().openFileDescriptor(uri, "r");
                if (pfd == null) {
                    nativePicked(PICK_FAILED, 2);
                    return;
                }
                // the native side owns the descriptor from here (it reads through the descriptor, never re-opening /proc/self/fd/N, and closes it)
                nativePicked(PICK_FILE, pfd.detachFd());
            } catch (Exception e) {
                Log.w(TAG, "open " + uri + ": " + e);
                nativePicked(PICK_FAILED, 2);
            }
            return;
        }
        copyTree(uri);
    }

    // ------------------------------------------------------------------------------------------------------------------
    // a picked folder: a content:// tree has no paths, so the game's folders are copied into the app's own storage
    // ------------------------------------------------------------------------------------------------------------------

    private static final class Doc {
        final String id;
        final String name;
        final boolean dir;
        final long size;

        Doc(String id, String name, boolean dir, long size) {
            this.id = id;
            this.name = name;
            this.dir = dir;
            this.size = size;
        }
    }

    /** A folder's entries. A provider may answer before it has them all (the Downloads one fills a second query of the same
     *  folder in the background and says so with EXTRA_LOADING): such an answer is asked again until it is complete. */
    private ArrayList<Doc> children(Uri tree, String parentId) {
        ArrayList<Doc> out = new ArrayList<>();
        Uri kids = DocumentsContract.buildChildDocumentsUriUsingTree(tree, parentId);
        String[] cols = {DocumentsContract.Document.COLUMN_DOCUMENT_ID, DocumentsContract.Document.COLUMN_DISPLAY_NAME,
            DocumentsContract.Document.COLUMN_MIME_TYPE, DocumentsContract.Document.COLUMN_SIZE};
        for (int attempt = 0; attempt < 100; attempt++) {
            out.clear();
            boolean loading = false;
            try (android.database.Cursor c = getContentResolver().query(kids, cols, null, null, null)) {
                if (c == null) {
                    Log.w(TAG, "list " + parentId + ": no cursor");
                    return out;
                }
                android.os.Bundle ex = c.getExtras();
                loading = ex != null && ex.getBoolean(DocumentsContract.EXTRA_LOADING, false);
                while (c.moveToNext()) {
                    boolean dir = DocumentsContract.Document.MIME_TYPE_DIR.equals(c.getString(2));
                    out.add(new Doc(c.getString(0), c.getString(1), dir, c.isNull(3) ? 0 : c.getLong(3)));
                }
            } catch (Exception e) {
                Log.w(TAG, "list " + parentId + ": " + e);
                return out;
            }
            if (!loading) {
                break;
            }
            try {
                Thread.sleep(100);
            } catch (InterruptedException e) {
                break;
            }
        }
        Log.i(TAG, "list " + parentId + ": " + out.size() + " entries");
        return out;
    }

    private static boolean isJunk(String n) {
        String l = n.toLowerCase(Locale.ROOT);
        return l.equals(".ds_store") || l.equals("thumbs.db") || l.equals("desktop.ini") || l.startsWith("._");
    }

    /** The folder (at most four levels down) that holds both GameData and FEData; its document id, or null. */
    private String findRoot(Uri tree, String id, int depth) {
        ArrayList<Doc> kids = children(tree, id);
        boolean gd = false;
        boolean fe = false;
        for (Doc d : kids) {
            if (d.dir && d.name.equalsIgnoreCase("GameData")) {
                gd = true;
            }
            if (d.dir && d.name.equalsIgnoreCase("FEData")) {
                fe = true;
            }
        }
        if (gd && fe) {
            return id;
        }
        if (depth >= 4) {
            return null;
        }
        for (Doc d : kids) {
            if (d.dir && !d.name.startsWith(".")) {
                String r = findRoot(tree, d.id, depth + 1);
                if (r != null) {
                    return r;
                }
            }
        }
        return null;
    }

    private void collect(Uri tree, String id, String rel, ArrayList<Object[]> files) {
        for (Doc d : children(tree, id)) {
            if (isJunk(d.name)) {
                continue;
            }
            String r = rel.isEmpty() ? d.name : rel + "/" + d.name;
            if (d.dir) {
                collect(tree, d.id, r, files);
            } else {
                files.add(new Object[] {d.id, r, d.size});
            }
        }
    }

    private void copyTree(final Uri tree) {
        if (treeCopyRunning) {
            return;
        }
        treeCopyRunning = true;
        new Thread(new Runnable() {
            @Override
            public void run() {
                try {
                    doCopyTree(tree);
                } catch (Throwable t) {
                    Log.w(TAG, "folder copy: " + t);
                    nativePicked(PICK_FAILED, 4);
                } finally {
                    treeCopyRunning = false;
                }
            }
        }, "setup-copy").start();
    }

    private void deleteAll(File f) {
        File[] kids = f.listFiles();
        if (kids != null) {
            for (File k : kids) {
                deleteAll(k);
            }
        }
        f.delete();
    }

    private void doCopyTree(Uri tree) throws Exception {
        String top = DocumentsContract.getTreeDocumentId(tree);
        String root = findRoot(tree, top, 0);
        Log.i(TAG, "folder pick: tree " + tree + ", top " + top + ", game root " + root);
        if (root == null) {
            nativePicked(PICK_FAILED, 1);
            return;
        }
        // GameData and FEData (the names as they are: the importer spells them right), and the three optional files beside them
        ArrayList<Object[]> files = new ArrayList<>();
        for (Doc d : children(tree, root)) {
            String l = d.name.toLowerCase(Locale.ROOT);
            if (d.dir && (l.equals("gamedata") || l.equals("fedata"))) {
                collect(tree, d.id, d.name, files);
            } else if (!d.dir && (l.equals("version.txt") || l.equals("fe.txt") || l.equals("nfs5.ini"))) {
                files.add(new Object[] {d.id, d.name, d.size});
            }
        }
        long total = 0;
        for (Object[] f : files) {
            total += (Long) f[2];
        }
        Log.i(TAG, "folder pick: " + files.size() + " files, " + total + " bytes to copy");
        File tmp = new File(android.system.Os.getenv("NFS_SETUP_TMP"));
        deleteAll(tmp);
        tmp.mkdirs();
        // the copy, then the importer's staging folder beside the game folder: twice the set and a margin
        long need = total + total / 10 + total;
        long free = new StatFs(tmp.getAbsolutePath()).getAvailableBytes();
        if (free < need) {
            nativePicked(PICK_NO_SPACE, (int) ((need + (1 << 20) - 1) >> 20));
            return;
        }
        // a few files at once: through the documents provider every file costs an open of its own (a call into the
        // provider's process), which one copy at a time waits for; the folders are made first, by this thread
        for (Object[] f : files) {
            new File(tmp, (String) f[1]).getParentFile().mkdirs();
        }
        final long totalF = total;
        final AtomicLong done = new AtomicLong();
        final AtomicLong lastReport = new AtomicLong();
        final long t0 = System.currentTimeMillis();
        ExecutorService pool = Executors.newFixedThreadPool(COPY_THREADS);
        ArrayList<Future<?>> jobs = new ArrayList<>();
        try {
            for (final Object[] f : files) {
                jobs.add(pool.submit(new java.util.concurrent.Callable<Void>() {
                    @Override
                    public Void call() throws Exception {
                        byte[] buf = new byte[256 << 10];
                        File out = new File(tmp, (String) f[1]);
                        Uri doc = DocumentsContract.buildDocumentUriUsingTree(tree, (String) f[0]);
                        try (InputStream in = getContentResolver().openInputStream(doc); OutputStream os = new FileOutputStream(out)) {
                            int n;
                            while (in != null && (n = in.read(buf)) > 0) {
                                os.write(buf, 0, n);
                                long d = done.addAndGet(n);
                                long now = System.currentTimeMillis();
                                long last = lastReport.get();
                                if (now - last > 150 && totalF > 0 && lastReport.compareAndSet(last, now)) {
                                    nativePicked(PICK_PROGRESS, (int) (d * 1000 / totalF));
                                }
                            }
                        }
                        return null;
                    }
                }));
            }
            // the first failure ends the copy (its exception goes up to copyTree's handler)
            for (Future<?> j : jobs) {
                try {
                    j.get();
                } catch (java.util.concurrent.ExecutionException e) {
                    throw (e.getCause() instanceof Exception) ? (Exception) e.getCause() : e;
                }
            }
        } finally {
            pool.shutdownNow();
        }
        Log.i(TAG, "folder pick: " + COPY_THREADS + " copies at once, " + (System.currentTimeMillis() - t0) + " ms");
        Log.i(TAG, "folder pick: copied " + done.get() + " bytes into " + tmp);
        nativePicked(PICK_FOLDER, 0);
    }

    // ------------------------------------------------------------------------------------------------------------------
    // the network receiver's announcement: NsdManager (the system's mDNS responder), the same DNS-SD record as the desktop's mdns-sd
    // ------------------------------------------------------------------------------------------------------------------

    private void startNsd(int port) {
        stopNsd();
        try {
            NsdManager nsd = (NsdManager) getSystemService(NSD_SERVICE);
            String name = android.system.Os.getenv("NFS_DEVICE_NAME");
            NsdServiceInfo info = new NsdServiceInfo();
            String shown = name == null || name.isEmpty() ? "OpenUnleashed" : name;
            // the instance name is the app's own: Android 14's advertiser refuses an instance name the device already uses for
            // another service type (an Android TV box announces its remote-control service under the device's name) and then
            // never answers; the sender lists the TXT `name`, the device's
            info.setServiceName(shown.equals("OpenUnleashed") ? shown : "OpenUnleashed (" + shown + ")");
            info.setServiceType(SERVICE_TYPE);
            info.setPort(port);
            info.setAttribute("v", String.valueOf(PROTOCOL_VERSION));
            info.setAttribute("name", shown);
            nsdListener = new NsdManager.RegistrationListener() {
                @Override
                public void onServiceRegistered(NsdServiceInfo i) {
                    Log.i(TAG, "NSD registered as " + i.getServiceName());
                    nativeNsd(1);
                }

                @Override
                public void onRegistrationFailed(NsdServiceInfo i, int code) {
                    Log.w(TAG, "NSD registration failed: " + code);
                    nativeNsd(0);
                }

                @Override
                public void onServiceUnregistered(NsdServiceInfo i) {
                    Log.i(TAG, "NSD unregistered");
                }

                @Override
                public void onUnregistrationFailed(NsdServiceInfo i, int code) {
                    Log.w(TAG, "NSD unregistration failed: " + code);
                }
            };
            nsd.registerService(info, NsdManager.PROTOCOL_DNS_SD, nsdListener);
        } catch (Exception e) {
            Log.w(TAG, "NSD: " + e);
            nsdListener = null;
            nativeNsd(0);
        }
    }

    private void stopNsd() {
        if (nsdListener == null) {
            return;
        }
        try {
            ((NsdManager) getSystemService(NSD_SERVICE)).unregisterService(nsdListener);
        } catch (Exception e) {
            Log.w(TAG, "NSD stop: " + e);
        }
        nsdListener = null;
    }

    @Override
    protected void onDestroy() {
        stopNsd();
        super.onDestroy();
    }
}
