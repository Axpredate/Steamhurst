# Local copy of steam-client-rs 0.2.0

Source: <https://crates.io/crates/steam-client-rs/0.2.0> (MIT, see `LICENSE`).
The generated `src/client/static_app_list.rs` table is left out. It is only used by the
non-default `static-app-list` feature.

## Patch: request/response calls now read the connection while they wait

In 0.2.0, `send_request_and_wait` and `send_unified_request_and_wait` wait on the job reply
channel. The reply is only processed inside `poll_event`, and no other code reads the
connection, so those calls never returned (for example `achievements list` and
`achievements unlock`).

`src/client/steam_client.rs` now has `wait_for_job_response`. It reads the connection with
`poll_event_timeout` in short steps until the reply completes the job or 30 seconds pass.
Events that arrive meanwhile stay in the event queue for the normal poller.

To update the copy, replace it with the new upstream source and re-apply this patch.
