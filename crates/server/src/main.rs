#![recursion_limit = "512"]

use axum::extract::DefaultBodyLimit;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use fio_adapters::PostgresAdapter;
use fio_app::{LiveStatus, ReadyStatus};
use serde_json::json;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tower_http::trace::TraceLayer;
use tracing_subscriber::EnvFilter;

mod agent_routines;
mod auth;
mod billing_reconciliation;
mod clients;
mod commercial_clock;
mod conversation;
mod costs;
mod decision_requests;
mod delivery_projection;
mod evidence;
mod goal_dependencies;
mod goal_signals;
mod goals;
mod integrations;
mod memory;
mod model_invocations;
mod plans;
mod preview_access;
mod project_facts;
mod retention;
mod send_decisions;
mod subscriptions;
mod tool_policies;

#[derive(Clone)]
struct AppState {
    db: PostgresAdapter,
    migrated: Arc<AtomicBool>,
    auth: auth::AuthConfig,
    integrations: integrations::GithubIntegrationConfig,
    default_workspace_cost_limit: i64,
    model_control: model_invocations::ModelControlConfig,
    evidence: evidence::EvidenceConfig,
}

async fn live() -> Json<LiveStatus> {
    Json(LiveStatus::ok())
}

async fn ready(state: axum::extract::State<AppState>) -> impl IntoResponse {
    if !state.migrated.load(Ordering::Relaxed) {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(ReadyStatus::unavailable()),
        );
    }

    match state.db.ping().await {
        Ok(()) => (StatusCode::OK, Json(ReadyStatus::ready())),
        Err(_) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(ReadyStatus::unavailable()),
        ),
    }
}

async fn migrate_when_available(db: PostgresAdapter, migrated: Arc<AtomicBool>) {
    loop {
        match db.migrate().await {
            Ok(_) => {
                migrated.store(true, Ordering::Relaxed);
                tracing::info!("migrações aplicadas");
                return;
            }
            Err(error) => {
                tracing::warn!(%error, "aguardando PostgreSQL para aplicar migrações");
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
    }
}

async fn openapi() -> Json<serde_json::Value> {
    Json(json!({
        "openapi": "3.1.0",
        "info": {
            "title": "Fio API",
            "version": "0.1.0",
            "description": "Contratos iniciais de saúde e autenticação. Rotas de objetivos, integrações e cobrança entram nas próximas entregas."
        },
        "paths": {
            "/health/live": {
                "get": {
                    "summary": "Indica que o processo está vivo",
                    "responses": { "200": { "description": "Processo ativo" } }
                }
            },
            "/health/ready": {
                "get": {
                    "summary": "Indica se dependências essenciais estão prontas",
                    "responses": {
                        "200": { "description": "Serviço pronto" },
                        "503": { "description": "Dependência indisponível" }
                    }
                }
            },
            "/v1/auth/github/start": {
                "get": {
                    "summary": "Inicia login GitHub com estado de uso único",
                    "responses": { "303": { "description": "Redireciona para o GitHub" }, "503": { "description": "Login não configurado" } }
                }
            },
            "/v1/auth/github/callback": {
                "get": {
                    "summary": "Consome o retorno GitHub e cria sessão revogável",
                    "responses": { "303": { "description": "Sessão criada" }, "401": { "description": "Estado ou código inválido" } }
                }
            },
            "/v1/auth/session": {
                "get": {
                    "summary": "Consulta a sessão autenticada e o espaço derivado no servidor",
                    "responses": { "200": { "description": "Sessão ativa" }, "401": { "description": "Sessão ausente, vencida ou revogada" } }
                }
            },
            "/v1/auth/logout": {
                "post": {
                    "summary": "Revoga a sessão após validação CSRF",
                    "responses": { "204": { "description": "Sessão revogada" }, "401": { "description": "Sessão inválida" }, "403": { "description": "CSRF inválido" } }
                }
            },
            "/v1/integrations/github/install/start": {
                "get": {
                    "summary": "Inicia instalação da GitHub App com estado autenticado de uso único",
                    "responses": { "303": { "description": "Redireciona para instalação" }, "401": { "description": "Sessão inválida" }, "503": { "description": "App não configurada" } }
                }
            },
            "/v1/integrations/github/callback": {
                "get": {
                    "summary": "Consome retorno da instalação e persiste somente repositórios concedidos",
                    "responses": { "303": { "description": "Instalação vinculada" }, "401": { "description": "Estado inválido" }, "409": { "description": "Instalação revogada" } }
                }
            },
            "/v1/integrations/github/installations": {
                "get": {
                    "summary": "Lista instalações e matriz mínima de permissões",
                    "responses": { "200": { "description": "Instalações do espaço autenticado" }, "401": { "description": "Sessão inválida" } }
                }
            },
            "/v1/integrations/github/installations/{installation_id}/repositories": {
                "get": {
                    "summary": "Lista apenas repositórios concedidos à instalação do espaço",
                    "responses": { "200": { "description": "Repositórios concedidos" }, "401": { "description": "Sessão inválida" }, "404": { "description": "Instalação ausente no espaço" } }
                }
            },
            "/v1/integrations/github/installations/{installation_id}/sync": {
                "post": {
                    "summary": "Sincroniza concessões com credencial de instalação curta, exigindo CSRF",
                    "responses": { "200": { "description": "Sincronização concluída" }, "401": { "description": "Sessão inválida" }, "403": { "description": "CSRF inválido" }, "409": { "description": "Instalação suspensa ou revogada" } }
                }
            },
            "/v1/integrations/github/installations/{installation_id}/plan": {
                "post": {
                    "summary": "Escolhe explicitamente integração incluída na franquia sem promover projetos automaticamente",
                    "responses": { "200": { "description": "Escolha aplicada ou repetida" }, "401": { "description": "Sessão inválida" }, "403": { "description": "CSRF inválido" }, "404": { "description": "Instalação ausente" }, "409": { "description": "Franquia ocupada ou conflito de idempotência" } }
                }
            },
            "/v1/webhooks/github": {
                "post": {
                    "summary": "Persiste eventos assinados antes de processá-los pela fila durável",
                    "responses": { "202": { "description": "Evento persistido ou duplicado" }, "400": { "description": "Tipo, ação ou corpo inválido" }, "401": { "description": "Assinatura inválida" }, "413": { "description": "Corpo acima do limite" } }
                }
            },
            "/v1/conversation/messages": {
                "get": { "summary": "Lista mensagens persistentes da conversa de forma incremental", "responses": { "200": { "description": "Mensagens" }, "401": { "description": "Sessão inválida" } } },
                "post": { "summary": "Guarda mensagem com chave idempotente", "responses": { "201": { "description": "Mensagem persistida ou repetida" }, "400": { "description": "Entrada inválida" } } }
            },
            "/v1/projects": {
                "get": { "summary": "Lista projetos, origem, HEAD e contagem de fatos", "responses": { "200": { "description": "Projetos" }, "401": { "description": "Sessão inválida" } } }
            },
            "/v1/projects/{project_id}/plan-selection": {
                "post": { "summary": "Inclui ou remove explicitamente projeto da franquia com auditoria e idempotência", "responses": { "200": { "description": "Escolha aplicada ou repetida" }, "400": { "description": "Entrada inválida" }, "401": { "description": "Sessão inválida" }, "403": { "description": "CSRF inválido" }, "404": { "description": "Projeto ausente" }, "409": { "description": "Franquia cheia, projeto arquivado ou chave em conflito" } } }
            },
            "/v1/projects/{project_id}/memory/facts": {
                "get": { "summary": "Lista fatos de memória e tombstones do projeto", "responses": { "200": { "description": "Fatos" }, "404": { "description": "Projeto ausente" } } },
                "post": { "summary": "Cria ou substitui fato rastreável com fonte, revisão, escopo e validade", "responses": { "201": { "description": "Fato persistido" }, "400": { "description": "Entrada inválida" } } }
            },
            "/v1/projects/{project_id}/memory/decisions": {
                "post": { "summary": "Vincula decisão a trecho aprovado, cliente, objetivo, revisão e vigência", "responses": { "201": { "description": "Decisão persistida" }, "400": { "description": "Entrada inválida" } } }
            },
            "/v1/projects/{project_id}/memory/context": {
                "get": { "summary": "Recupera contexto autorizado por projeto, cliente, objetivo, texto e limite de bytes", "responses": { "200": { "description": "Contexto e fontes incluídas" }, "404": { "description": "Projeto ausente" } } }
            },
            "/v1/memory/facts/{fact_id}/correct": {
                "post": { "summary": "Corrige fato com histórico e nova revisão interna", "responses": { "200": { "description": "Fato corrigido" }, "409": { "description": "Fato esquecido" } } }
            },
            "/v1/memory/facts/{fact_id}/forget": {
                "post": { "summary": "Esquece conteúdo e derivados preservando tombstone", "responses": { "200": { "description": "Fato esquecido" }, "404": { "description": "Fato ausente" } } }
            },
            "/v1/memory/facts/{fact_id}/revoke-preference": {
                "post": { "summary": "Revoga preferência reutilizável explícita", "responses": { "200": { "description": "Preferência revogada" }, "409": { "description": "Não é preferência reutilizável" } } }
            },
            "/v1/memory/decisions/{decision_id}/revoke": {
                "post": { "summary": "Revoga decisão de memória antes do fim da vigência", "responses": { "200": { "description": "Decisão revogada" }, "404": { "description": "Decisão ausente ou já revogada" } } }
            },
            "/v1/tools": {
                "get": { "summary": "Lista registro tipado de ferramentas, destino, efeito, custo e disponibilidade", "responses": { "200": { "description": "Ferramentas registradas" } } }
            },
            "/v1/tool-grants": {
                "post": { "summary": "Cria concessão delimitada por capacidade, escopo, custo, usos e prazo", "responses": { "201": { "description": "Concessão criada" }, "400": { "description": "Concessão inválida" } } }
            },
            "/v1/tool-grants/{grant_id}/revoke": {
                "post": { "summary": "Revoga concessão antes de efeitos posteriores", "responses": { "200": { "description": "Concessão revogada" }, "404": { "description": "Concessão ausente" } } }
            },
            "/v1/tool-executions": {
                "post": { "summary": "Avalia política, audita decisão e enfileira somente execução autorizada", "responses": { "201": { "description": "Execução autorizada" }, "403": { "description": "Negada antes do efeito" }, "409": { "description": "Idempotência divergente" } } }
            },
            "/v1/tool-executions/{execution_id}": {
                "get": { "summary": "Consulta estado e resultado da execução autorizada", "responses": { "200": { "description": "Execução" }, "404": { "description": "Execução ausente" } } }
            },
            "/v1/tool-executions/{execution_id}/cancel": {
                "post": { "summary": "Cancela execução pendente ou solicita interrupção de microVM em execução", "responses": { "200": { "description": "Cancelada ou solicitação registrada" }, "409": { "description": "Terminal" } } }
            },
            "/v1/tool-policy-audit": {
                "get": { "summary": "Lista decisões de política sem segredos, com revisão, motivo e resultado", "responses": { "200": { "description": "Auditoria" } } }
            },
            "/v1/decisions": {
                "get": { "summary": "Lista decisões humanas versionadas com alternativas, evidência, custo, validade e digest", "responses": { "200": { "description": "Decisões" }, "401": { "description": "Sessão inválida" } } }
            },
            "/v1/decisions/{decision_id}": {
                "get": { "summary": "Consulta uma decisão e sua trilha de auditoria", "responses": { "200": { "description": "Decisão e eventos" }, "404": { "description": "Decisão ausente" } } }
            },
            "/v1/decisions/{decision_id}/resolve": {
                "post": { "summary": "Aprova, recusa ou adia uma decisão somente na versão, digest e validade atuais", "responses": { "200": { "description": "Resposta registrada" }, "409": { "description": "Decisão vencida, substituída ou já respondida" } } }
            },
            "/v1/decisions/{decision_id}/rules": {
                "post": { "summary": "Salva separadamente uma regra delimitada por projeto, trecho, digest e validade", "responses": { "201": { "description": "Regra criada" }, "200": { "description": "Mesma regra repetida" }, "409": { "description": "Decisão mudou ou já possui regra diferente" } } }
            },
            "/v1/goals/{goal_id}/send-decisions": {
                "post": { "summary": "Prepara decisão pontual de envio em modo teste com destinatário, texto, mídia, ambiente e custo", "responses": { "201": { "description": "Decisão de envio criada" }, "200": { "description": "Mesma operação repetida" }, "409": { "description": "Escopo, saldo ou ferramenta indisponível" } } }
            },
            "/v1/goals/{goal_id}/dependencies": {
                "post": { "summary": "Cria vínculo explícito, versionado e acíclico entre objetivos", "responses": { "201": { "description": "Vínculo criado" }, "200": { "description": "Mesmo vínculo repetido" }, "409": { "description": "Ciclo, revisão ou escopo inválido" } } },
                "get": { "summary": "Lista vínculos e eventos de dependência do objetivo" }
            },
            "/v1/goals/prioritized": {
                "get": { "summary": "Ordena objetivos por dependência, prioridade, prazo e idade com alternância justa entre projetos", "responses": { "200": { "description": "Ordem determinística" } } }
            },
            "/v1/notification-preferences": {
                "get": { "summary": "Consulta fuso, horário, silêncio, limite simultâneo e pausa total" },
                "put": { "summary": "Atualiza preferências de rotinas e notificações", "responses": { "200": { "description": "Preferências atualizadas" }, "400": { "description": "Fuso, horário ou limite inválido" } } }
            },
            "/v1/agent-routines": {
                "post": { "summary": "Cria rotina determinística por horário local ou evento persistido para resumo, terceiros ou retorno devido", "responses": { "201": { "description": "Rotina criada" }, "200": { "description": "Mesma rotina repetida" }, "409": { "description": "Chave com configuração diferente" } } },
                "get": { "summary": "Lista rotinas com próximo agendamento e cursor" }
            },
            "/v1/agent-routines/{routine_id}": {
                "patch": { "summary": "Pausa, retoma, silencia ou reagenda rotina local/de evento com versão esperada", "responses": { "200": { "description": "Rotina atualizada" }, "409": { "description": "Versão divergente" } } }
            },
            "/v1/agent-notifications": {
                "get": { "summary": "Lista notificações determinísticas deduplicadas por causa e revisão" }
            },
            "/v1/projects/{project_id}/facts/summary": {
                "get": {
                    "summary": "Projeta fatos GitHub, estado de checks, lacunas e próxima ação de um projeto",
                    "responses": { "200": { "description": "Projeção parcial com origem dos fatos" }, "404": { "description": "Projeto ausente" } }
                }
            },
            "/v1/goals": {
                "post": {
                    "summary": "Cria objetivo versionado com chave idempotente e critérios",
                    "responses": { "201": { "description": "Objetivo criado" }, "200": { "description": "Resposta idempotente repetida" }, "409": { "description": "Chave reutilizada com payload diferente" } }
                },
                "get": {
                    "summary": "Lista objetivos do espaço autenticado",
                    "responses": { "200": { "description": "Objetivos" }, "401": { "description": "Sessão inválida" } }
                }
            },
            "/v1/goals/{goal_id}": {
                "get": {
                    "summary": "Lê objetivo, critérios, revisão e próximo passo",
                    "responses": { "200": { "description": "Objetivo" }, "404": { "description": "Objetivo ausente" } }
                },
                "patch": {
                    "summary": "Edita objetivo com versão esperada e nova revisão",
                    "responses": { "200": { "description": "Objetivo editado" }, "409": { "description": "Conflito de versão ou evento tardio" } }
                }
            },
            "/v1/goals/{goal_id}/history": {
                "get": { "summary": "Lista histórico materializado do objetivo", "responses": { "200": { "description": "Histórico" }, "404": { "description": "Objetivo ausente" } } }
            },
            "/v1/goals/{goal_id}/plans": {
                "post": { "summary": "Cria rascunho editável de plano a partir de inferência concluída", "responses": { "201": { "description": "Plano criado" }, "200": { "description": "Resposta idempotente repetida" }, "409": { "description": "Inferência, revisão ou ambiguidade impede criação" } } },
                "get": { "summary": "Lista planos, extração, perguntas, cursor e passos", "responses": { "200": { "description": "Planos" } } }
            },
            "/v1/goal-plans/{plan_id}": {
                "patch": { "summary": "Edita rascunho de plano com revisão esperada e validação tipada; espera pode nomear um check GitHub exato", "responses": { "200": { "description": "Plano editado" }, "409": { "description": "Conflito de revisão ou estado" } } }
            },
            "/v1/goal-plans/{plan_id}/interrupt": {
                "post": { "summary": "Interrompe plano ativo com motivo explícito e impede trabalho adicional após a pausa", "responses": { "200": { "description": "Plano pausado" }, "409": { "description": "Revisão ou estado não interrompível" } } }
            },
            "/v1/goal-plans/{plan_id}/cancel": {
                "post": { "summary": "Cancela plano ativo/pausado com motivo e descarta trabalho atrasado", "responses": { "200": { "description": "Plano cancelado" }, "409": { "description": "Revisão ou estado não cancelável" } } }
            },
            "/v1/goal-plans/{plan_id}/resume": {
                "post": { "summary": "Retoma espera autorizada ou interrupção manual sem inferência ociosa; checks nomeados também retomam pelo webhook durável", "responses": { "200": { "description": "Plano retomado" }, "409": { "description": "Cursor ou revisão não retomável" } } }
            },
            "/v1/goal-plans/{plan_id}/revisions": {
                "get": { "summary": "Lista revisões imutáveis do plano", "responses": { "200": { "description": "Revisões" } } }
            },
            "/v1/goal-plans/{plan_id}/activate": {
                "post": { "summary": "Ativa plano revisado com respostas tipadas às perguntas essenciais, limites, captura de ferramentas e primeiro passo somente leitura", "responses": { "200": { "description": "Plano ativo" }, "409": { "description": "Revisão, ambiguidade, ferramenta indisponível ou plano ativo divergente" } } }
            },
            "/v1/goals/{goal_id}/model-invocations": {
                "post": { "summary": "Autoriza inferência de modelo com reserva combinada de modelo/execução, fila durável e modelo explícito", "responses": { "201": { "description": "Invocação criada" }, "200": { "description": "Resposta idempotente repetida" }, "409": { "description": "Modelo, orçamento ou autorização indisponível" } } },
                "get": { "summary": "Lista recibos sanitizados de invocações com medição de execução do objetivo", "responses": { "200": { "description": "Invocações" } } }
            },
            "/v1/account/plan": {
                "get": {
                    "summary": "Consulta catálogo, contrato imutável, uso e histórico da assinatura em modo teste",
                    "responses": { "200": { "description": "Assinatura e catálogo" }, "401": { "description": "Sessão inválida" } }
                }
            },
            "/v1/account/commercial-test-clock": {
                "get": {
                    "summary": "Consulta a data comercial efetiva e o override de teste do espaço",
                    "responses": { "200": { "description": "Relógio comercial de teste" }, "401": { "description": "Sessão inválida" }, "404": { "description": "Fora do modo de teste" } }
                },
                "post": {
                    "summary": "Avança a data comercial de teste do espaço de forma idempotente e auditada, sem retroceder",
                    "responses": { "201": { "description": "Relógio avançado" }, "200": { "description": "Repetição reconciliada" }, "409": { "description": "Conflito ou retrocesso" } }
                }
            },
            "/v1/account/billing-customer": {
                "post": {
                    "summary": "Associa cliente de cobrança de teste ao espaço com unicidade e sem cartão",
                    "responses": { "201": { "description": "Cliente criado" }, "200": { "description": "Cliente existente reconciliado" }, "403": { "description": "CSRF ou usuário sem ser dono" } }
                }
            },
            "/v1/account/checkout-sessions": {
                "post": { "summary": "Cria checkout idempotente em provedor de teste sem cartão nem concessão", "responses": { "201": { "description": "Checkout criado" }, "200": { "description": "Resposta idempotente" }, "409": { "description": "Conflito, preço indisponível ou checkout em processamento" } } }
            },
            "/v1/account/checkout-sessions/{checkout_id}/return": {
                "post": { "summary": "Marca retorno de checkout de teste como processamento pendente, sem conceder acesso", "responses": { "200": { "description": "Retorno registrado" }, "409": { "description": "Estado não retornável" } } }
            },
            "/v1/account/billing-reconciliation": {
                "get": { "summary": "Mostra a última conciliação auditada de eventos comerciais de teste sem corrigir saldo automaticamente", "responses": { "200": { "description": "Conciliação disponível ou ainda não executada" }, "403": { "description": "Somente dono" } } }
            },
            "/v1/account/billing-subscription/cancel": {
                "post": { "summary": "Cancela renovação da assinatura de teste com auditoria, preservando períodos pagos até o fim", "responses": { "200": { "description": "Cancelamento registrado ou repetido" }, "403": { "description": "Somente dono" }, "404": { "description": "Assinatura inexistente" }, "409": { "description": "Período inexistente" } } }
            },
            "/v1/account/billing-subscription/reverse-cancellation": {
                "post": { "summary": "Reverte cancelamento da assinatura de teste antes da data efetiva com evento imutável", "responses": { "200": { "description": "Reversão registrada ou repetida" }, "403": { "description": "Somente dono" }, "404": { "description": "Assinatura inexistente" }, "409": { "description": "Sem cancelamento vigente, encerrada ou data efetiva atingida" } } }
            },
            "/v1/account/billing-reactivation-consent": {
                "post": { "summary": "Registra consentimento explícito, temporário e de uso único para reativação por novo checkout de teste", "responses": { "201": { "description": "Consentimento registrado" }, "200": { "description": "Consentimento vigente repetido" }, "400": { "description": "Confirmação ausente" }, "403": { "description": "Somente dono" }, "409": { "description": "Reativação não exigida ou reversão ainda disponível" } } }
            },
            "/v1/account/preview-access/withdraw": {
                "post": { "summary": "Revoga sessões de prévia do espaço com confirmação, idempotência e trilha imutável, sem apagar dados", "responses": { "201": { "description": "Retirada registrada" }, "200": { "description": "Resposta idempotente repetida" }, "400": { "description": "Confirmação ou chave inválida" }, "403": { "description": "Somente dono" } } }
            },
            "/v1/account/billing-subscription/plan-change": {
                "post": { "summary": "Agenda upgrade/downgrade de teste para o próximo ciclo sem prorrateio", "responses": { "201": { "description": "Mudança agendada" }, "200": { "description": "Resposta idempotente repetida" }, "409": { "description": "Mudança, seleção ou assinatura indisponível" } } }
            },
            "/v1/account/billing-subscription/plan-change/cancel": {
                "post": { "summary": "Cancela mudança de plano agendada antes da renovação", "responses": { "200": { "description": "Mudança cancelada ou nenhuma agendada" }, "403": { "description": "Somente dono" } } }
            },
            "/v1/account/billing-portal-session": {
                "post": { "summary": "Cria sessão curta de portal de cobrança em modo teste vinculada ao cliente do espaço", "responses": { "201": { "description": "Portal criado" }, "403": { "description": "Somente dono" }, "404": { "description": "Cliente de cobrança inexistente" } } }
            },
            "/v1/account/billing-portal-sessions/revoke-open": {
                "post": { "summary": "Revoga sessões abertas do portal de cobrança de teste do espaço", "responses": { "200": { "description": "Sessões revogadas" }, "403": { "description": "Somente dono" } } }
            },
            "/v1/billing-test-portal": {
                "get": { "summary": "Lê portal de cobrança de teste por token de uso curto sem expor espaço nem outro cliente", "responses": { "200": { "description": "Portal disponível" }, "404": { "description": "Token inválido" }, "410": { "description": "Token expirado" } } }
            },
            "/v1/billing-test-portal/cancel": {
                "post": { "summary": "Cancela renovação pelo portal de teste somente na assinatura do cliente vinculado ao token", "responses": { "200": { "description": "Cancelamento registrado ou repetido" }, "404": { "description": "Token inválido" }, "410": { "description": "Token expirado" } } }
            },
            "/v1/billing-test-portal/reverse-cancellation": {
                "post": { "summary": "Reverte cancelamento antes da data efetiva somente na assinatura vinculada ao token de portal", "responses": { "200": { "description": "Reversão registrada ou repetida" }, "404": { "description": "Token inválido" }, "409": { "description": "Sem cancelamento vigente ou data efetiva atingida" }, "410": { "description": "Token expirado" } } }
            },
            "/v1/billing/test-provider/events": {
                "post": { "summary": "Recebe confirmação, renovação, falha, estorno ou encerramento HMAC do provedor de teste com ambiente test, persiste evento, deduplica efeito de fatura e aplica efeito auditado atomicamente", "responses": { "200": { "description": "Evento confirmado ou reconciliado" }, "202": { "description": "Sessão desconhecida" }, "401": { "description": "Assinatura inválida" }, "409": { "description": "Valor, ambiente, evento ou estado divergente" } } }
            },
            "/v1/account/trial-invitations/accept": {
                "post": {
                    "summary": "Consome convite trial controlado sem criar cobrança ou renovação automática",
                    "responses": { "200": { "description": "Avaliação ativada ou repetida" }, "400": { "description": "Token malformado" }, "401": { "description": "Sessão inválida" }, "403": { "description": "CSRF ou convite inválido/expirado" }, "409": { "description": "Convite consumido, versão retirada ou espaço já com período" } }
                }
            },
            "/v1/goals/{goal_id}/costs": {
                "get": { "summary": "Mostra limite do período, teto do objetivo, reservas e lançamentos", "responses": { "200": { "description": "Custos e saldos" }, "404": { "description": "Objetivo ausente" } } }
            },
            "/v1/goals/{goal_id}/cost-reservations": {
                "post": { "summary": "Reserva o pior caso calculável de uma operação paga", "responses": { "201": { "description": "Reserva criada" }, "200": { "description": "Reserva repetida" }, "409": { "description": "Limite insuficiente ou chave divergente" } } }
            },
            "/v1/cost-reservations/{reservation_id}/settle": {
                "post": { "summary": "Liquida uso reportado uma vez e devolve o restante", "responses": { "201": { "description": "Uso liquidado" }, "200": { "description": "Recibo repetido" }, "409": { "description": "Conflito de recibo, reserva fechada ou excesso" } } }
            },
            "/v1/cost-reservations/{reservation_id}/release": {
                "post": { "summary": "Libera reserva somente após ausência confirmada de efeito", "responses": { "200": { "description": "Reserva liberada" }, "409": { "description": "Resultado incerto ou reserva fechada" } } }
            },
            "/v1/cost-reservations/{reservation_id}/uncertain": {
                "post": { "summary": "Marca timeout/resultado incerto sem liberar saldo", "responses": { "200": { "description": "Reserva incerta" }, "409": { "description": "Reserva fechada" } } }
            },
            "/v1/usage-entries/{entry_id}/credit-adjustment": {
                "post": { "summary": "Cria ajuste compensatório imutável sem alterar o lançamento original", "responses": { "201": { "description": "Ajuste criado" }, "200": { "description": "Ajuste repetido" }, "409": { "description": "Ajuste inválido ou recibo divergente" } } }
            },
            "/v1/goals/{goal_id}/evidence-manifests": {
                "post": { "summary": "Cria manifesto versionado de evidência", "responses": { "201": { "description": "Manifesto criado" }, "200": { "description": "Manifesto repetido" }, "409": { "description": "Conflito de idempotência" } } },
                "get": { "summary": "Lista manifestos e metadados de objetos do objetivo", "responses": { "200": { "description": "Manifestos" } } }
            },
            "/v1/evidence-manifests/{manifest_id}/objects": {
                "post": { "summary": "Guarda artefato sanitizado fora do PostgreSQL", "responses": { "201": { "description": "Objeto ativo" }, "422": { "description": "Sanitização ou formato bloqueado" }, "413": { "description": "Tamanho excedido" } } }
            },
            "/v1/evidence-objects/{object_id}/links": {
                "post": { "summary": "Cria link curto autorizado no espaço", "responses": { "201": { "description": "Link criado" }, "410": { "description": "Objeto indisponível" } } }
            },
            "/v1/evidence-objects/{object_id}/content": {
                "get": { "summary": "Serve objeto privado após sessão, espaço, link válido e checksum", "responses": { "200": { "description": "Conteúdo" }, "403": { "description": "Link inválido" }, "409": { "description": "Checksum divergente" }, "410": { "description": "Expirado ou removido" } } }
            },
            "/v1/goals/{goal_id}/signals": {
                "get": { "summary": "Lista resultados de sinais que retomaram o objetivo", "responses": { "200": { "description": "Sinais e provas" }, "404": { "description": "Objetivo ausente" } } }
            },
            "/v1/goals/{goal_id}/pause": {
                "post": { "summary": "Pausa objetivo com versão esperada", "responses": { "200": { "description": "Pausado" }, "409": { "description": "Conflito" } } }
            },
            "/v1/goals/{goal_id}/resume": {
                "post": { "summary": "Retoma objetivo pausado", "responses": { "200": { "description": "Retomado" }, "409": { "description": "Conflito" } } }
            },
            "/v1/goals/{goal_id}/cancel": {
                "post": { "summary": "Cancela objetivo e ignora eventos tardios", "responses": { "200": { "description": "Cancelado" }, "409": { "description": "Conflito" } } }
            }
        }
    }))
}

fn app(state: AppState) -> Router {
    Router::new()
        .route("/health/live", get(live))
        .route("/health/ready", get(ready))
        .route("/v1/openapi.json", get(openapi))
        .route("/v1/auth/github/start", get(auth::start_github))
        .route("/v1/auth/github/callback", get(auth::callback_github))
        .route("/v1/auth/session", get(auth::session))
        .route("/v1/auth/logout", post(auth::logout))
        .route(
            "/v1/integrations/github/install/start",
            get(integrations::start_install),
        )
        .route(
            "/v1/integrations/github/callback",
            get(integrations::callback_install),
        )
        .route(
            "/v1/integrations/github/installations",
            get(integrations::list_installations),
        )
        .route(
            "/v1/integrations/github/installations/{installation_id}/repositories",
            get(integrations::list_repositories),
        )
        .route(
            "/v1/integrations/github/installations/{installation_id}/sync",
            post(integrations::sync_installation),
        )
        .route(
            "/v1/integrations/github/installations/{installation_id}/plan",
            post(integrations::select_integration_plan),
        )
        .route("/v1/webhooks/github", post(integrations::webhook))
        .route(
            "/v1/conversation/messages",
            get(conversation::list_messages).post(conversation::create_message),
        )
        .route("/v1/projects", get(project_facts::list_projects))
        .route(
            "/v1/projects/{project_id}/plan-selection",
            post(project_facts::select_project_plan),
        )
        .route(
            "/v1/projects/{project_id}/facts/summary",
            get(project_facts::facts_summary),
        )
        .route(
            "/v1/projects/{project_id}/memory/facts",
            post(memory::upsert_fact).get(memory::list_facts),
        )
        .route(
            "/v1/projects/{project_id}/memory/decisions",
            post(memory::create_decision),
        )
        .route(
            "/v1/projects/{project_id}/memory/context",
            get(memory::memory_context),
        )
        .route(
            "/v1/memory/facts/{fact_id}/correct",
            post(memory::correct_fact),
        )
        .route(
            "/v1/memory/facts/{fact_id}/forget",
            post(memory::forget_fact),
        )
        .route(
            "/v1/memory/facts/{fact_id}/revoke-preference",
            post(memory::revoke_preference),
        )
        .route(
            "/v1/memory/decisions/{decision_id}/revoke",
            post(memory::revoke_decision),
        )
        .route("/v1/tools", get(tool_policies::list_tools))
        .route("/v1/tool-grants", post(tool_policies::create_grant))
        .route(
            "/v1/tool-grants/{grant_id}/revoke",
            post(tool_policies::revoke_grant),
        )
        .route("/v1/tool-executions", post(tool_policies::execute_tool))
        .route(
            "/v1/tool-executions/{execution_id}",
            get(tool_policies::get_execution),
        )
        .route(
            "/v1/tool-executions/{execution_id}/cancel",
            post(tool_policies::cancel_execution),
        )
        .route(
            "/v1/tool-policy-audit",
            get(tool_policies::list_policy_audit),
        )
        .route(
            "/v1/decisions",
            get(decision_requests::list_decision_requests),
        )
        .route(
            "/v1/decisions/{decision_id}",
            get(decision_requests::get_decision_request),
        )
        .route(
            "/v1/decisions/{decision_id}/resolve",
            post(decision_requests::respond_decision_request),
        )
        .route(
            "/v1/decisions/{decision_id}/rules",
            post(decision_requests::save_decision_rule),
        )
        .route(
            "/v1/goals/{goal_id}/send-decisions",
            post(send_decisions::create_send_decision),
        )
        .route(
            "/v1/goals/{goal_id}/dependencies",
            post(goal_dependencies::create_goal_dependency)
                .get(goal_dependencies::list_goal_dependencies),
        )
        .route(
            "/v1/goals/prioritized",
            get(agent_routines::list_prioritized_goals),
        )
        .route(
            "/v1/notification-preferences",
            get(agent_routines::get_notification_preferences)
                .put(agent_routines::put_notification_preferences),
        )
        .route(
            "/v1/agent-routines",
            post(agent_routines::create_agent_routine).get(agent_routines::list_agent_routines),
        )
        .route(
            "/v1/agent-routines/{routine_id}",
            patch(agent_routines::patch_agent_routine),
        )
        .route(
            "/v1/agent-notifications",
            get(agent_routines::list_agent_notifications),
        )
        .route(
            "/v1/clients",
            post(clients::create_client).get(clients::list_clients),
        )
        .route(
            "/v1/goals/{goal_id}/evidence-manifests",
            post(evidence::create_manifest).get(evidence::list_goal_manifests),
        )
        .route(
            "/v1/evidence-manifests/{manifest_id}/objects",
            post(evidence::create_object),
        )
        .route(
            "/v1/evidence-objects/{object_id}/links",
            post(evidence::create_link),
        )
        .route(
            "/v1/evidence-objects/{object_id}/content",
            get(evidence::get_content),
        )
        .route("/v1/goals", post(goals::create_goal).get(goals::list_goals))
        .route(
            "/v1/goals/{goal_id}",
            get(goals::get_goal).patch(goals::patch_goal),
        )
        .route(
            "/v1/goals/{goal_id}/delivery-projection",
            get(delivery_projection::delivery_projection),
        )
        .route("/v1/goals/{goal_id}/history", get(goals::goal_history))
        .route("/v1/goals/{goal_id}/signals", get(goals::goal_signals))
        .route("/v1/account/plan", get(subscriptions::account_plan))
        .route(
            "/v1/account/commercial-test-clock",
            get(commercial_clock::commercial_test_clock)
                .post(commercial_clock::advance_commercial_test_clock),
        )
        .route(
            "/v1/account/billing-reconciliation",
            get(billing_reconciliation::billing_reconciliation),
        )
        .route(
            "/v1/account/billing-customer",
            post(subscriptions::ensure_billing_customer),
        )
        .route(
            "/v1/account/checkout-sessions",
            post(subscriptions::create_checkout_session),
        )
        .route(
            "/v1/account/checkout-sessions/{checkout_id}/return",
            post(subscriptions::return_checkout_session),
        )
        .route(
            "/v1/account/billing-subscription/cancel",
            post(subscriptions::cancel_billing_subscription),
        )
        .route(
            "/v1/account/billing-subscription/reverse-cancellation",
            post(subscriptions::reverse_billing_subscription_cancellation),
        )
        .route(
            "/v1/account/billing-reactivation-consent",
            post(subscriptions::create_billing_reactivation_consent),
        )
        .route(
            "/v1/account/preview-access/withdraw",
            post(preview_access::withdraw_preview_access),
        )
        .route(
            "/v1/account/billing-subscription/plan-change",
            post(subscriptions::create_billing_plan_change),
        )
        .route(
            "/v1/account/billing-subscription/plan-change/cancel",
            post(subscriptions::cancel_billing_plan_change),
        )
        .route(
            "/v1/account/billing-portal-session",
            post(subscriptions::create_billing_portal_session),
        )
        .route(
            "/v1/account/billing-portal-sessions/revoke-open",
            post(subscriptions::revoke_billing_portal_sessions),
        )
        .route(
            "/v1/billing-test-portal",
            get(subscriptions::read_billing_test_portal),
        )
        .route(
            "/v1/billing-test-portal/cancel",
            post(subscriptions::cancel_billing_test_portal),
        )
        .route(
            "/v1/billing-test-portal/reverse-cancellation",
            post(subscriptions::reverse_billing_test_portal_cancellation),
        )
        .route(
            "/v1/billing/test-provider/events",
            post(subscriptions::billing_test_webhook),
        )
        .route(
            "/v1/account/trial-invitations/accept",
            post(subscriptions::accept_trial_invitation),
        )
        .route("/v1/goals/{goal_id}/costs", get(costs::goal_costs))
        .route(
            "/v1/goals/{goal_id}/plans",
            post(plans::create_goal_plan).get(plans::list_goal_plans),
        )
        .route("/v1/goal-plans/{plan_id}", patch(plans::patch_goal_plan))
        .route(
            "/v1/goal-plans/{plan_id}/revisions",
            get(plans::list_goal_plan_revisions),
        )
        .route(
            "/v1/goal-plans/{plan_id}/activate",
            post(plans::activate_goal_plan),
        )
        .route(
            "/v1/goal-plans/{plan_id}/interrupt",
            post(plans::interrupt_goal_plan),
        )
        .route(
            "/v1/goal-plans/{plan_id}/cancel",
            post(plans::cancel_goal_plan),
        )
        .route(
            "/v1/goal-plans/{plan_id}/resume",
            post(plans::resume_goal_plan),
        )
        .route(
            "/v1/goals/{goal_id}/model-invocations",
            post(model_invocations::create_model_invocation)
                .get(model_invocations::list_model_invocations),
        )
        .route(
            "/v1/goals/{goal_id}/cost-reservations",
            post(costs::reserve_cost),
        )
        .route(
            "/v1/cost-reservations/{reservation_id}/settle",
            post(costs::settle_cost),
        )
        .route(
            "/v1/cost-reservations/{reservation_id}/release",
            post(costs::release_cost),
        )
        .route(
            "/v1/cost-reservations/{reservation_id}/uncertain",
            post(costs::mark_cost_uncertain),
        )
        .route(
            "/v1/usage-entries/{entry_id}/credit-adjustment",
            post(costs::credit_adjustment),
        )
        .route("/v1/goals/{goal_id}/pause", post(goals::pause_goal))
        .route("/v1/goals/{goal_id}/resume", post(goals::resume_goal))
        .route("/v1/goals/{goal_id}/cancel", post(goals::cancel_goal))
        .with_state(state)
        .layer(DefaultBodyLimit::max(4 * 1024 * 1024))
        .layer(TraceLayer::new_for_http())
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let database_url = std::env::var("DATABASE_URL")
        .unwrap_or_else(|_| "postgres://fio_app:fio_app@127.0.0.1:5432/fio".to_string());
    let migration_database_url = std::env::var("MIGRATION_DATABASE_URL")
        .unwrap_or_else(|_| "postgres://fio_migrator:fio_migrator@127.0.0.1:5432/fio".to_string());
    let bind = std::env::var("FIO_BIND").unwrap_or_else(|_| "127.0.0.1:4100".to_string());
    let pool_size = std::env::var("FIO_DB_POOL")
        .ok()
        .and_then(|value| value.parse::<u32>().ok())
        .unwrap_or(4);
    let db = PostgresAdapter::lazy(&database_url, pool_size)?;
    let migration_db = PostgresAdapter::lazy(&migration_database_url, 1)?;
    let migrated = Arc::new(AtomicBool::new(false));
    tokio::spawn(migrate_when_available(migration_db, migrated.clone()));
    let address: SocketAddr = bind.parse()?;
    let listener = tokio::net::TcpListener::bind(address).await?;

    let app_state = AppState {
        db,
        migrated,
        auth: auth::AuthConfig::from_env(),
        integrations: integrations::GithubIntegrationConfig::from_env(),
        model_control: model_invocations::ModelControlConfig::from_env(),
        evidence: evidence::EvidenceConfig::from_env(),
        default_workspace_cost_limit: std::env::var("FIO_DEFAULT_WORKSPACE_COST_LIMIT")
            .ok()
            .and_then(|value| value.parse::<i64>().ok())
            .filter(|value| *value >= 0)
            .unwrap_or(30),
    };
    let scheduler_config = fio_adapters::scheduler::SchedulerConfig {
        worker_id: format!("api-{address}"),
        batch_size: 4,
        lease_seconds: 30,
        poll_interval: Duration::from_millis(200),
        kinds: vec!["process_github_webhook".into()],
    };
    let _github_webhook_worker = fio_adapters::scheduler::spawn_job_worker(
        app_state.db.pool().clone(),
        scheduler_config,
        std::sync::Arc::new(integrations::GithubWebhookJobHandler::new(
            app_state.clone(),
        )),
    );

    let routine_scheduler_config = fio_adapters::scheduler::SchedulerConfig {
        worker_id: format!("routines-{address}"),
        batch_size: 2,
        lease_seconds: 30,
        poll_interval: Duration::from_millis(200),
        kinds: vec!["agent_routine".into()],
    };
    let _agent_routine_worker = fio_adapters::scheduler::spawn_job_worker(
        app_state.db.pool().clone(),
        routine_scheduler_config,
        std::sync::Arc::new(agent_routines::AgentRoutineJobHandler::new(
            app_state.clone(),
        )),
    );

    let evidence_scheduler_config = fio_adapters::scheduler::SchedulerConfig {
        worker_id: format!("evidence-{address}"),
        batch_size: 2,
        lease_seconds: 30,
        poll_interval: Duration::from_millis(200),
        kinds: vec!["evidence_retention".into()],
    };
    let _evidence_retention_worker = fio_adapters::scheduler::spawn_job_worker(
        app_state.db.pool().clone(),
        evidence_scheduler_config,
        std::sync::Arc::new(evidence::EvidenceRetentionJobHandler::new(
            app_state.clone(),
        )),
    );

    let artifact_import_scheduler_config = fio_adapters::scheduler::SchedulerConfig {
        worker_id: format!("artifact-import-{address}"),
        batch_size: 1,
        lease_seconds: 30,
        poll_interval: Duration::from_millis(200),
        kinds: vec!["project_artifact_import".into()],
    };
    let _project_artifact_import_worker = fio_adapters::scheduler::spawn_job_worker(
        app_state.db.pool().clone(),
        artifact_import_scheduler_config,
        std::sync::Arc::new(evidence::ProjectArtifactImportJobHandler::new(
            app_state.clone(),
        )),
    );

    let billing_scheduler_config = fio_adapters::scheduler::SchedulerConfig {
        worker_id: format!("billing-{address}"),
        batch_size: 2,
        lease_seconds: 30,
        poll_interval: Duration::from_millis(200),
        kinds: vec!["billing_reconciliation".into()],
    };
    let _billing_reconciliation_worker = fio_adapters::scheduler::spawn_job_worker(
        app_state.db.pool().clone(),
        billing_scheduler_config,
        std::sync::Arc::new(
            billing_reconciliation::BillingReconciliationJobHandler::new(app_state.clone()),
        ),
    );

    let tool_scheduler_config = fio_adapters::scheduler::SchedulerConfig {
        worker_id: format!("tools-{address}"),
        batch_size: 2,
        lease_seconds: 30,
        poll_interval: Duration::from_millis(200),
        kinds: vec!["tool_execution".into()],
    };
    let _tool_execution_worker = fio_adapters::scheduler::spawn_job_worker(
        app_state.db.pool().clone(),
        tool_scheduler_config,
        std::sync::Arc::new(tool_policies::ToolExecutionJobHandler::new(
            app_state.clone(),
        )),
    );

    let project_prepare_scheduler_config = fio_adapters::scheduler::SchedulerConfig {
        worker_id: format!("project-prepare-{address}"),
        batch_size: 1,
        lease_seconds: 30,
        poll_interval: Duration::from_millis(200),
        kinds: vec!["project_package_prepare".into()],
    };
    let _project_package_prepare_worker = fio_adapters::scheduler::spawn_job_worker(
        app_state.db.pool().clone(),
        project_prepare_scheduler_config,
        std::sync::Arc::new(tool_policies::ProjectPackagePrepareJobHandler::new(
            app_state.clone(),
        )),
    );
    let project_prepare_reconcile_state = app_state.clone();
    tokio::spawn(async move {
        loop {
            if let Err(error) = tool_policies::reconcile_dead_project_package_prepares(
                &project_prepare_reconcile_state,
            )
            .await
            {
                tracing::warn!(%error, "falha ao reconciliar preparações mortas de pacote");
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    });

    tracing::info!(%address, "servidor Fio ouvindo");
    axum::serve(listener, app(app_state)).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{AppState, app};
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use fio_adapters::PostgresAdapter;
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;
    use tower::ServiceExt;

    #[tokio::test]
    async fn liveness_nao_depende_do_banco() {
        let db = PostgresAdapter::lazy("postgres://fio:fio@127.0.0.1:1/fio", 1).unwrap();
        let response = app(AppState {
            db,
            migrated: Arc::new(AtomicBool::new(false)),
            auth: crate::auth::AuthConfig::test(),
            integrations: crate::integrations::GithubIntegrationConfig::test(),
            default_workspace_cost_limit: 10000,
            model_control: crate::model_invocations::ModelControlConfig::from_env(),
            evidence: crate::evidence::EvidenceConfig::test(),
        })
        .oneshot(
            Request::builder()
                .uri("/health/live")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn openapi_esta_disponivel_sem_banco() {
        let db = PostgresAdapter::lazy("postgres://fio:fio@127.0.0.1:1/fio", 1).unwrap();
        let response = app(AppState {
            db,
            migrated: Arc::new(AtomicBool::new(false)),
            auth: crate::auth::AuthConfig::test(),
            integrations: crate::integrations::GithubIntegrationConfig::test(),
            default_workspace_cost_limit: 10000,
            model_control: crate::model_invocations::ModelControlConfig::from_env(),
            evidence: crate::evidence::EvidenceConfig::test(),
        })
        .oneshot(
            Request::builder()
                .uri("/v1/openapi.json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn readiness_falha_quando_banco_esta_indisponivel() {
        let db = PostgresAdapter::lazy("postgres://fio:fio@127.0.0.1:1/fio", 1).unwrap();
        let response = app(AppState {
            db,
            migrated: Arc::new(AtomicBool::new(true)),
            auth: crate::auth::AuthConfig::test(),
            integrations: crate::integrations::GithubIntegrationConfig::test(),
            default_workspace_cost_limit: 10000,
            model_control: crate::model_invocations::ModelControlConfig::from_env(),
            evidence: crate::evidence::EvidenceConfig::test(),
        })
        .oneshot(
            Request::builder()
                .uri("/health/ready")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    }
}
