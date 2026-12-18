# Termkyn

Una app de [Axiokyn](https://axiokyn.com). Terminal para Linux, simple y completa, con el mismo
diseño, los mismos ajustes y los mismos estilos que [Dokyn](https://github.com/Axiokyn/Dokyn).

Es **un solo archivo** que no usa ninguna biblioteca del sistema: anda igual en cualquier
distribución, vieja o nueva, con Wayland o con X11, en equipos de 64 bits (x86_64) y ARM (aarch64).

| Medido en KDE Plasma 6 (Ryzen 5 5600) | |
|---|---|
| Memoria de una ventana | 11 a 18 MB |
| Procesador en reposo | 0 % |
| Mostrar 128 MB de texto | 1,6 segundos |
| Tamaño de la AppImage | 6 MB |

## Instalarla

Bajar la AppImage, darle permiso de ejecución y abrirla. Para que quede en el menú de aplicaciones:
**Ajustes, Acerca de, Instalar**, o desde otra terminal:

```
chmod +x Termkyn-*.AppImage
./Termkyn-*.AppImage --instalar
```

Se copia a la carpeta del usuario y no toca nada del sistema. `termkyn --desinstalar` borra todo lo
que creó y deja la configuración. Si ya se usa Dokyn, la primera vez toma su aspecto: idioma, color
de acento, botones de la ventana y fondo.

## Qué trae

- **Comandos que se reconocen** (bash, zsh y fish, sin configurar nada): una marca verde o roja al
  costado de cada uno, con el error y cuánto tardó. Con el mouse sobre el comando aparecen los
  botones para copiar lo que respondió o repetirlo, y al subir por una respuesta larga arriba queda
  a la vista qué comando fue.
- **Avisos**: cuando un comando largo termina y se está en otra ventana. Al tocarlo, vuelve a él.
- **Cuidado a la vista**: la barra se pone roja como administrador y naranja en otro equipo.
- **Pestañas y paneles**: se arrastran, se dividen a la derecha o abajo, se agrandan, y se puede
  escribir en todos a la vez. Al arrancar puede volver a abrir las de la última vez.
- **Desplegable**: una terminal que baja desde un borde con una tecla y se esconde sola.
- **Un buscador de acciones** (Ctrl + Mayús + P): escribir dos letras alcanza para encontrar
  cualquier cosa, también los comandos que ya se usaron.
- **Enlaces y archivos**: con Ctrl y un clic, o con el teclado (Ctrl + Mayús + L).
- **Pegar sin sustos**: si son varias líneas, primero muestra lo que se va a pegar.
- **Copiar con Ctrl+C**: si hay texto seleccionado, copia; si no, corta el programa como siempre.
- **Imágenes en el texto** (protocolos de Kitty, iTerm2 y Sixel), íconos de las Nerd Fonts, signos
  unidos, emojis en color, subrayados de todo tipo y el teclado completo para los editores.
- **Ajustes que se ven**: cada opción dice en una frase qué hace y lleva su dibujo, que la muestra
  en acción al pasar el mouse. Los cambios se aplican al instante en todas las ventanas.
- **En tu idioma**: español, inglés, portugués de Brasil, francés, alemán e italiano. Toma solo el
  del sistema y se puede elegir otro.

## Desde otra terminal

```
termkyn [opciones] [carpeta o programa]

-e, --ejecutar …   Corre ese programa en vez del intérprete. Va al final.
--carpeta=…        Empieza en esa carpeta.
--desplegable      Muestra o esconde la desplegable (para un atajo de teclado).
--ajustes          Abre los ajustes.
--instalar         La copia a tu carpeta y la suma al menú de aplicaciones.
--desinstalar      Borra lo que se creó al instalar (la configuración queda).
```

Las opciones también valen en inglés (`--run`, `--folder`, `--dropdown`, `--settings`, `--install`,
`--uninstall`). La configuración está en `~/.config/termkyn/config.toml`.

## Seguridad

- Ningún programa de adentro puede leer lo copiado, ni escribir solo en la línea de comandos.
- Un enlace no corre programas: si lleva a uno, se abre la carpeta donde está.
- Lo que se pega no puede traer teclas escondidas.
- No usa la red.

## Compilarla

Hace falta Rust 1.95 y `curl`, nada más: ni compilador de C ni paquetes `-dev`.

```
./compilar.sh              # el ejecutable para este tipo de equipo (x86_64)
./compilar.sh aarch64      # para ARM
./empaquetar.sh            # las dos AppImage, en dist/
cargo test --workspace     # las pruebas
```

Cómo está repartido: `termkyn-vt` entiende lo que mandan los programas y guarda el texto,
`termkyn-core` dibuja y decide (sin ventanas, por eso se prueba entero sin pantalla), `termkyn` habla
con Wayland, X11 y el sistema, y `empaquetar` arma la AppImage.

## Licencia

MIT. Las fuentes y bibliotecas que lleva adentro están en [LICENCIAS.md](LICENCIAS.md).
