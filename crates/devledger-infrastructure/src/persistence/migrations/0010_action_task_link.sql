-- A next action may be linked to one board task (ADR 0032). The link is one
-- way: the task does not own the action, so deleting the task only clears
-- the column. The application layer keeps the action in the task's project.
ALTER TABLE next_actions
    ADD COLUMN task_id TEXT REFERENCES board_tasks (id) ON DELETE SET NULL;

CREATE INDEX idx_actions_task ON next_actions (task_id) WHERE task_id IS NOT NULL;
