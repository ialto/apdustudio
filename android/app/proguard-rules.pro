# The app needs no rule of its own: no reflection, no serialization by name.

# Nothing reaches Android's log in a release build: a bug report collects it, and an exchange's
# bytes, a pairing token or a key must never be in one. The app logs nothing today; these rules
# keep a call added later, or a library's, out of the release, and the build checks that none is
# left (checkReleaseLogs in build.gradle.kts). On Android, System.out, System.err and
# java.util.logging go to the log too. The app writes to no PrintStream of its own: one added
# later would lose its prints in a release.
-assumenosideeffects class android.util.Log {
    public static int v(...);
    public static int d(...);
    public static int i(...);
    public static int w(...);
    public static int e(...);
    public static int wtf(...);
    public static int println(...);
}
-assumevalues class android.util.Log {
    public static boolean isLoggable(java.lang.String, int) return false;
}
-assumenosideeffects class java.io.PrintStream {
    public void print(...);
    public void println(...);
    public java.io.PrintStream printf(...);
    public java.io.PrintStream format(...);
    public void write(...);
    public java.io.PrintStream append(...);
}
-assumenosideeffects class java.lang.Throwable {
    public void printStackTrace();
}
-assumenosideeffects class java.util.logging.Logger {
    public void log(...);
    public void logp(...);
    public void logrb(...);
    public void severe(...);
    public void warning(...);
    public void info(...);
    public void config(...);
    public void fine(...);
    public void finer(...);
    public void finest(...);
    public void entering(...);
    public void exiting(...);
    public void throwing(...);
}
