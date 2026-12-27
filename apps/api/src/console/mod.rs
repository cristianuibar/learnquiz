mod import;

use crate::{domain::media, jobs::generation};
use laravel::schedule::Schedule;

pub fn register(schedule: &mut Schedule, _: &laravel::config::Config) {
    schedule
        .call(|| async {
            media::delete_old_revocations(laravel::now().timestamp().as_millisecond())
                .await
                .map(|_| ())
        })
        .every_minute()
        .name("push:cleanup");
    schedule
        .call(|| async {
            media::send_due_learning_pushes(laravel::now().timestamp().as_millisecond())
                .await
                .map(|_| ())
        })
        .every_fifteen_minutes()
        .name("push:due");
    schedule
        .call(generation::sweep)
        .every_minute()
        .name("generation:sweep");
    schedule
        .call(generation::drain)
        .every_minute()
        .name("generation:drain");
}
