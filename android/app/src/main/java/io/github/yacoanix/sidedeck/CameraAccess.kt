package io.github.yacoanix.sidedeck

/** Where the camera permission stands after the user tapped "Scan QR". Pure, unit tested. */
enum class CameraAccess {
    NO_CAMERA,
    GRANTED,
    ASK,
    DENIED,

    /** Android will not show the question again: only the system settings can change it. */
    DENIED_FOREVER,
    ;

    companion object {
        /** When "Scan QR" is tapped. */
        fun onTap(hasCamera: Boolean, granted: Boolean): CameraAccess = when {
            !hasCamera -> NO_CAMERA
            granted -> GRANTED
            else -> ASK
        }

        /**
         * After the system dialog. [canAskAgain] is `shouldShowRequestPermissionRationale`; a dismissed dialog gives
         * an empty result, which is a plain refusal.
         */
        fun afterRequest(answered: Boolean, granted: Boolean, canAskAgain: Boolean): CameraAccess = when {
            granted -> GRANTED
            !answered || canAskAgain -> DENIED
            else -> DENIED_FOREVER
        }
    }
}
