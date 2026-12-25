import android.app.UiAutomation;
import android.graphics.Rect;
import android.view.accessibility.AccessibilityNodeInfo;
import java.io.BufferedReader;
import java.io.InputStreamReader;

/**
 * Tells what the emulator's screen shows, for `phone.py`: for each line it
 * is sent, every element's place and words. `uiautomator dump` reads a
 * screen only once nothing on it moves.
 */
public class ReadScreen {
    public static void main(String[] args) throws Exception {
        Class<?> shell = Class.forName("com.android.uiautomator.core.UiAutomationShellWrapper");
        Object wrapper = shell.getConstructor().newInstance();
        shell.getMethod("connect").invoke(wrapper);
        UiAutomation automation = (UiAutomation) shell.getMethod("getUiAutomation").invoke(wrapper);
        BufferedReader asked = new BufferedReader(new InputStreamReader(System.in));
        System.out.println("ready");
        while (asked.readLine() != null) {
            automation.clearCache();
            StringBuilder told = new StringBuilder();
            read(automation.getRootInActiveWindow(), told);
            System.out.println(told + "end");
        }
        System.exit(0);
    }

    private static void read(AccessibilityNodeInfo node, StringBuilder told) {
        if (node == null || !node.isVisibleToUser()) return;
        Rect at = new Rect();
        node.getBoundsInScreen(at);
        told.append(at.left).append(' ').append(at.top).append(' ').append(at.right).append(' ').append(at.bottom)
            .append('\t').append(plain(node.getText())).append('\t').append(plain(node.getContentDescription()))
            .append('\n');
        for (int child = 0; child < node.getChildCount(); child++) read(node.getChild(child), told);
    }

    private static String plain(CharSequence words) {
        return words == null ? "" : words.toString().replaceAll("[\t\n\r]+", " ");
    }
}
