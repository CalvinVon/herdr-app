# herdr-shell

Herdr's QuickJS mod runtime and GPUI bridge.

## Provenance and maintenance

This crate originated from upstream [`gpui-kit`](https://github.com/longbridge/gpui-kit)
`crates/shell` at commit `1ccf011`, plus Herdr's changes.

From this point on, `herdr-shell` is Herdr's own code rather than a vendored copy kept in
sync with upstream. Upstream improvements are ported by behavior rather than merged.

## Document search and source locations

`EditorState.search(query, index = 0)` highlights literal, Unicode case-insensitive
matches and reveals the requested occurrence without changing focus or selection.
The result is `{ query, count, index, pending }`: indices are zero-based and wrap
in either direction, and no matches reports `index: -1`. An empty query clears
the highlights and pending reveal. Repeating the same request leaves scrolling
alone. Call search from `init` or event handlers. Editors answer synchronously;
after an editor `change` event, call search again to refresh a custom count label.

Markdown uses retained native state and searches the text that actually renders,
so emphasis delimiters and link destinations are not matches:

```js
// init:
this.document = TextViewState.markdown(markdown);
this.document.on("search", (result, cx) => {
  this.findResult = result;
  cx.notify();
});
this.findResult = this.document.search("query");

// render:
TextView.new(this.document).selectable(true).scrollable(true);

// event handlers:
this.document.search("query", this.findResult.index + 1);
this.document.set_text(updatedMarkdown);
this.document.search("");
```

Large Markdown documents parse asynchronously. While parsing, search reports
`pending: true, count: 0, index: -1`; the retained query is searched and revealed
when parsing finishes, and `on("search", (result, cx) => ...)` reports the result,
including after `set_text`. Matching and reveal offsets stay in native UTF-8;
JavaScript passes occurrence indices, so surrogate pairs need no offset conversion.
The original native renderer, link callbacks, selection and copy behavior remain
available. Release retained document state with `release()` when its view is disposed.

`EditorState.reveal_line(line, column = 1)` reveals a 1-based source line and
Unicode-scalar column, unfolds the line and highlights it for 1200 ms. Coordinates
must be finite positive integers; positions beyond the document clamp to its end.
Repeated requests restart the highlight. Focus, selection, content and search stay
unchanged. Call it from `init` or event handlers.

## Cached retained views

Retained views can opt into native subtree caching with `entity.cached()`.
Call it in `render`, then give the returned element an explicit non-auto width
and height, for example `this.body.cached().w_full().h(32)` or
`this.sweep.cached().absolute().size_full()`. Percentages require a sized
parent. Styles and handlers on this builder belong to its outer container;
the retained view fills that container. Missing or auto dimensions produce a
render diagnostic. Use `.child(entity)` for content measured intrinsically.

An animation inside a retained child still traverses its ancestors, but clean
cached siblings can reuse native layout and paint instead of materializing.
Put unchanged content in retained siblings to benefit; ordinary elements on
the ancestor still materialize. Direct parent notifications, changed bounds,
text style or clipping, and full-window refreshes invalidate the relevant
caches. Replaying an ancestor rebases nested caches' scene, input and text
layout ranges to the new frame before they can be reused.
Animation timing, ordering and inline compositing are unchanged.

## License

Licensed under the Apache License, Version 2.0. See [`LICENSE-APACHE`](LICENSE-APACHE)
beside this crate and `THIRD-PARTY-NOTICES` at the repository root.
