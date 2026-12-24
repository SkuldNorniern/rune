# Rune

Desktop web browser written in Rust, with its own engine.

Status: in development. Daily sites are being made to work one by one.

- Window and interface: [Aurea](https://github.com/SkuldNorniern/aurea), drawn on the GPU when there is one
- Web engine: [Celeris](https://github.com/SkuldNorniern/celeris)
- JavaScript: [Liora](https://github.com/SkuldNorniern/liora)

## What it has

- Tabs, history, downloads, find in page, session restore
- Tab bar on the side or on top, fixed or floating, light and dark
- Address suggestions and site icons
- English and Korean, with Korean text input

## Use

Rust 1.90 or newer.

```bash
cargo run --release
```

`AUREA_RENDERER=cpu` turns GPU drawing off.

## Source

- `src/app` what the browser does on each action
- `src/browser` tabs, navigation, downloads, session
- `src/engine` the link to Celeris
- `src/storage` settings, history, icons
- `src/ui` the interface

## License

Apache-2.0
