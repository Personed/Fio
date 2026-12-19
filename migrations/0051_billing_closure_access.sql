CREATE OR REPLACE FUNCTION fio_billing_closure_active(
    p_workspace_id UUID,
    p_provider_subscription_id TEXT
) RETURNS BOOLEAN
LANGUAGE sql
STABLE
SECURITY INVOKER
SET search_path = pg_catalog, public
AS $$
    SELECT EXISTS(
        SELECT 1
        FROM billing_subscriptions subscription
        JOIN billing_subscription_closures closure
          ON closure.workspace_id = subscription.workspace_id
         AND closure.billing_subscription_id = subscription.id
        WHERE subscription.workspace_id = p_workspace_id
          AND subscription.provider_subscription_id = p_provider_subscription_id
          AND closure.effective_date <= CURRENT_DATE
    )
$$;

REVOKE ALL ON FUNCTION fio_billing_closure_active(UUID, TEXT) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION fio_billing_closure_active(UUID, TEXT) TO fio_app;
