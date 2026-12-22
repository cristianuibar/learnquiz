CREATE TABLE `push_revocations` (
	`hash` text PRIMARY KEY NOT NULL,
	`revoked_at` integer NOT NULL
);
--> statement-breakpoint
CREATE INDEX `push_revocations_revoked_at_idx` ON `push_revocations` (`revoked_at`);--> statement-breakpoint
ALTER TABLE `push_subscriptions` ADD `release_hash` text;