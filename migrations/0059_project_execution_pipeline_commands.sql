ALTER TABLE project_execution_packages
    ADD COLUMN commands JSONB;

UPDATE project_execution_packages
SET commands = jsonb_build_array(
    jsonb_build_object(
        'entry_name', entry_name,
        'command_args', command_args
    )
);

ALTER TABLE project_execution_packages
    ALTER COLUMN commands SET NOT NULL;

ALTER TABLE project_execution_packages
    ADD CONSTRAINT project_execution_packages_commands_shape
    CHECK (
        jsonb_typeof(commands) = 'array'
        AND jsonb_array_length(commands) BETWEEN 1 AND 4
    );
