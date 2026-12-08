Fuentes incluidas, ambas con licencia SIL Open Font License 1.1 (redistribuibles):

- JetBrains Mono — © 2020 The JetBrains Mono Project Authors (https://github.com/JetBrains/JetBrainsMono)
- Inter — © 2016 The Inter Project Authors (https://github.com/rsms/inter)

Texto completo de la licencia: https://openfontlicense.org

Inter va en dos versiones con los mismos pesos, reducidas a los caracteres latinos, griegos y
cirílicos con fontTools (sin funciones OpenType):

- `Inter-*.otf` (macOS y Linux): la versión normal, con el renderizado por defecto de egui.
- `Inter-*.ttf` (solo Windows): la versión TrueType con hinting ("Inter Hinted for Windows" de
  Inter 3.19), que con el ajuste a la rejilla de píxeles se ve nítida a escala 100 % (#83).

La interfaz usa Inter por defecto en todos los sistemas. Segoe UI, la fuente de Windows, se puede
elegir en Settings → Fonts (se lee de `%WINDIR%\Fonts`, no se incluye), pero sin ClearType se ve peor
que Inter (#83).
