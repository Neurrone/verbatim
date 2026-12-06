# verbatim-reader-windows

The rewrite's readers on Windows: the calls the listener and the outposts make,
as the Windows `Platform` of
[verbatim-reader-rules-rewrite](verbatim-reader-rules-rewrite.md), and the
threads that make them. It is in the Windows tier and in no role, so it may
reach both roles' logic crates while neither reaches it. Its code is safe:
every unsafe call is in the wrapper crates, [verbatim-uia](verbatim-uia.md),
[verbatim-ia2](verbatim-ia2.md) and [verbatim-win32](verbatim-win32.md).
