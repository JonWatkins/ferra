# Open files are watched with the system's notifications

With `watch-files`, the folders holding open files, and those the file tree lists, are watched with the system's file notifications (the `notify` crate: inotify, FSEvents, `ReadDirectoryChangesW`, kqueue), each folder on its own and not the folders inside it (`files::FolderWatch`). A notification only says something changed in a folder: it wakes the event loop, and a moment later the files are checked as they are on focus (`stamp`, `recheck`). Before this, the loop looked at every open file and listed folder once a second.

We watch folders rather than files because a save that writes a new file and renames it over the old one (ferra's own, and most editors') replaces the file a watch follows. We don't watch the project recursively: on macOS that would mean hearing about every build in `target/`, and the folders that matter are few. Notifications only prompt a check rather than being trusted to say what changed, so a lost, doubled or out-of-order one costs a check, never a wrong reload.

## Consequences

- A new dependency, `notify`, with its platform backends (FSEvents only on macOS, not kqueue).
- A folder that can't be watched (not there yet, or over the system's limit: notify allows FSEvents about one root per 12 open files, 21 under macOS's default of 256) puts the editor back to looking once a second, and trying that folder again, until every folder is watched. So the worst case is how it was before.
- Network filesystems may send nothing. Focus coming back, switching buffers and `:checktime` still check there, as before.
- A change heard while a reload can't land (mid-insert, an operator pending) waits without waking the loop, and is checked after the next key that leaves the editor resting.
- Only the event loop watches (`App::watch_files`); tests that drive the app check by hand unless they start it.
- The open files' repository folders (`.git`, each on its own) are watched the same way, in a watch of their own, so git staging, committing or switching branches elsewhere has its state (staged text, status, branch) read again a moment later rather than on focus. So that the editor doesn't hear itself, reading git never writes (`GIT_OPTIONAL_LOCKS=0`: `git status` doesn't refresh the index); its own actions are heard, at the cost of one more read.
