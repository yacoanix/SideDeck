# The only JS bridge method is annotated with @JavascriptInterface and must keep its name.
-keepclassmembers class io.github.yacoanix.sidedeck.MainActivity$Bridge {
    @android.webkit.JavascriptInterface <methods>;
}
