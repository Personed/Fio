ALTER TABLE project_execution_packages
    ADD COLUMN dependencies JSONB;

UPDATE project_execution_packages
SET dependencies = '[]'::jsonb;

ALTER TABLE project_execution_packages
    ALTER COLUMN dependencies SET NOT NULL;

ALTER TABLE project_execution_packages
    ADD CONSTRAINT project_execution_packages_dependencies_shape
    CHECK (
        jsonb_typeof(dependencies) = 'array'
        AND jsonb_array_length(dependencies) <= 8
    );
