COMMENT ON TABLE auth_identities IS
    'Infraestrutura global de pré-autenticação: consulta interna exata por provedor/ID estável, sem conteúdo de negócio. O acesso autenticado continuará derivando workspace no servidor.';

COMMENT ON TABLE auth_states IS
    'Estado OAuth transitório com nonce apenas em hash, consumo único e expiração curta; ainda não existe workspace autenticado nesta etapa.';

COMMENT ON TABLE auth_session_index IS
    'Índice global interno de sessão consultado somente por hash exato de token de alta entropia. Os detalhes permanecem em auth_sessions sob RLS.';
