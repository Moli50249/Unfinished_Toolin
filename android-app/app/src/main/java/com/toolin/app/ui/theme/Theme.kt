package com.toolin.app.ui.theme

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.colorResource
import com.toolin.app.R

@Composable
internal fun ToolinTheme(content: @Composable () -> Unit) {
    MaterialTheme(
        colorScheme = darkColorScheme(
            background = colorResource(R.color.toolin_background),
            surface = colorResource(R.color.toolin_background),
            surfaceContainer = Color(0xFF232323),
            surfaceContainerHigh = Color(0xFF2A2A2A),
            onBackground = Color(0xFFF5F5F5),
            onSurface = Color(0xFFF5F5F5),
            onSurfaceVariant = Color(0xFFA3A3A3),
            primary = Color(0xFFF5F5F5),
            onPrimary = Color(0xFF121212),
            secondaryContainer = Color(0xFF303030),
            onSecondaryContainer = Color(0xFFF5F5F5),
            tertiary = Color(0xFFF59E0B),
            outline = Color(0xFF777777),
        ),
        content = content,
    )
}
