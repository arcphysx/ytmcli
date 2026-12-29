# The solver

`yt.solver.lib.min.js` and `yt.solver.core.min.js` are unchanged files from release 0.9.0 of
[yt-dlp/ejs](https://github.com/yt-dlp/ejs/releases), which is in the public domain (Unlicense). The first one also
contains astring (MIT) and meriyah (ISC). Their licenses are at the top of the file.

They find the recipe for YouTube's codes inside YouTube's own player. When that changes so much that they no longer
work, replace both files with those of a newer release, and raise `EDITION` in `src/codes.rs`.

```
e6fe4b2737342acc9d89fa5f92d396327f70e4eb440502559dd10698db4eeb92  yt.solver.lib.min.js
0d53402acfb7633a0cef0f7721a4c6afcaf535e69b9929b3735cd91d86b4d304  yt.solver.core.min.js
```
