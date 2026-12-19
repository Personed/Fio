import React, { useEffect, useMemo, useRef, useState } from 'react';
import { createRoot } from 'react-dom/client';
import './styles.css';

type Area = 'conversa' | 'projetos' | 'decisoes';
type Carregamento = 'verificando' | 'pronto' | 'erro' | 'expirado';

type Sessao = {
  user_id: string;
  workspace_id: string;
  display_name: string;
  workspace_name: string;
  workspace_slug: string;
};

type UsoPlano = {
  used: number;
  reserved: number;
  external_reserved_not_debited: number;
  available: number;
};

type PeriodoPlano = {
  period_start: string;
  period_end: string;
  plan_key: string;
  catalog_version: number;
  provider_subscription_id?: string;
  closure_effective_date?: string | null;
  access_state: string;
  scheduled?: boolean;
  temporal_state?: 'scheduled' | 'current' | 'expired';
  period_kind?: 'initial' | 'renewal';
  limit_amount: number;
  currency: string;
  contract_digest: string;
  usage: UsoPlano;
};

type PeriodoComercialMinimo = {
  period_start: string;
  period_end: string;
  temporal_state?: 'scheduled' | 'current' | 'expired';
};

function rotuloPeriodoComercial(periodo: PeriodoComercialMinimo, rotuloBase: string, closureEffectiveDate?: string | null) {
  if (closureEffectiveDate && periodo.period_start >= closureEffectiveDate) return 'franquia encerrada pela data efetiva';
  if (closureEffectiveDate && periodo.period_end > closureEffectiveDate) return 'franquia limitada pela data efetiva do encerramento';
  if (periodo.temporal_state === 'expired') return 'vencida';
  return rotuloBase;
}

type CatalogoPlano = {
  plan_key: string;
  version: number;
  display_name: string;
  lifecycle_status: string;
  currency: string;
  periodicity: string;
  price: {
    amount_minor: number | null;
    currency: string | null;
    test_hypothesis: boolean;
  };
  conversion?: {
    credits_per_execution_minute?: number;
    rounding?: string;
  };
  usage_estimate?: {
    estimation_kind?: string;
    price_disclosure?: string;
    execution_minutes_included: number;
    credits_per_execution_minute?: number | null;
    rounding?: string | null;
    example?: {
      continuous_seconds: number;
      billable_minutes: number;
      credits: number | null;
    };
    included_minute_average_price?: {
      amount_decimal: string;
      currency: string;
      basis: string;
      not_overage_price: boolean;
    } | null;
    example_usage_price_estimate?: {
      amount_decimal: string;
      currency: string;
      basis: string;
      not_overage_price: boolean;
    } | null;
    additional_usage?: string;
    external_costs?: {
      policy?: string | null;
      test_provider_amount_minor?: number;
      currency?: string;
      coverage?: string;
      double_debit?: string;
    };
  };
  limits: {
    active_projects: number;
    concurrent_operations: number;
    included_units: number;
    execution_minutes: number;
    media_retention_days: number;
    message_units: number;
    integration_units: number;
  };
};

type ClienteCobranca = {
  id: string;
  provider: string;
  provider_customer_id: string;
  status: string;
  payer_role?: string;
  payment_scope?: string;
  created_by_workspace_owner?: boolean | null;
};

type CheckoutTeste = {
  id: string;
  plan_key: string;
  catalog_version: number;
  amount_minor: number;
  currency: string;
  status: 'created' | 'returned' | 'expired' | 'cancelled' | 'completed';
  trial_conversion?: {
    trial_period_end: string;
    paid_period_start_rule: string;
  } | null;
};

type AssinaturaCobranca = {
  id: string;
  provider: string;
  provider_subscription_id: string;
  plan_key: string;
  catalog_version: number;
  amount_minor: number;
  currency: string;
  periodicity: string;
  status: string;
  cancel_effective_date: string | null;
  cancellation_reason: string | null;
  cancellation_reversal_available?: boolean;
  closure_effective_date?: string | null;
  closure_reason?: string | null;
};

type AjustePagamento = {
  adjustment_kind: 'refund';
  amount_minor: number;
  currency: string;
  period_start: string;
  reason: string;
  created_at: string;
};

type EventoCancelamento = {
  requested_at: string;
  reason: string;
  effective_date: string;
  status_before_cancellation: 'active' | 'past_due';
  reversal?: {
    reversed_at: string;
    reason: string;
    confirmation_source: string;
  } | null;
};

type ConsentimentoReativacao = {
  id: string;
  prior_billing_subscription_id: string;
  consent_version: string;
  notice: string;
  expires_at: string;
  consumed_at?: string | null;
  idempotent_replay?: boolean;
};

type ReativacaoComercial = {
  required: boolean;
  reason?: 'closed_subscription' | 'cancelled_subscription_after_effective_date' | null;
  consent_version?: string;
  notice?: string;
  active_consent?: ConsentimentoReativacao | null;
};

type AcessoPreviaConta = {
  unrevoked_sessions: number;
  access_active_sessions?: number;
  expired_unrevoked_sessions?: number;
  revoked_sessions: number;
  withdrawal_available: boolean;
  latest_withdrawal?: {
    id: string;
    created_at: string;
    unrevoked_before: number;
    already_revoked: number;
    revoked_now: number;
  } | null;
  retention_note?: string;
};

type PoliticaRetencao = {
  cancellation_is_not_deletion?: boolean;
  evidence_object_bytes?: {
    counts?: {
      retained_until_object_deadline: number;
      due_for_expiry: number;
      expired_awaiting_delete: number;
      deleted_after_expiry: number;
    };
  };
};

type MudancaPlano = {
  id: string;
  billing_subscription_id: string;
  from_plan_key: string;
  to_plan_key: string;
  from_amount_minor: number;
  to_amount_minor: number;
  currency: string;
  periodicity: string;
  effective_period_start: string;
  status: 'scheduled' | 'cancelled' | 'applied';
  idempotent_replay?: boolean;
};

type PortalAssinaturaTeste = {
  plan_key: string;
  status: string;
  amount_minor: number;
  currency: string;
  periodicity: string;
  cancel_effective_date: string | null;
  cancellation_reversal_available?: boolean;
  closure_effective_date?: string | null;
  closure_reason?: string | null;
};

type PortalPeriodoTeste = {
  period_start: string;
  period_end: string;
  access_state: string;
  scheduled: boolean;
  temporal_state?: 'scheduled' | 'current' | 'expired';
  period_kind?: 'initial' | 'renewal';
};

type PortalCobrancaTesteDados = {
  session_state?: string;
  provider?: string;
  provider_portal_session_id?: string;
  expires_at?: string;
  subscription: PortalAssinaturaTeste | null;
  payment_adjustments?: AjustePagamento[];
  latest_cancellation?: EventoCancelamento | null;
  periods: PortalPeriodoTeste[];
};

type ContaPlano = {
  current: PeriodoPlano | null;
  history: PeriodoPlano[];
  catalog: CatalogoPlano[];
  billing_customer: ClienteCobranca | null;
  commercial_roles?: {
    schema?: string;
    workspace_subscription_payer?: {
      role?: string;
      pays_for?: string;
      billing_customer_created_by_workspace_owner?: boolean | null;
      distinct_from_delivery_preview_recipient?: boolean;
    };
    delivery_preview_recipient?: {
      role?: string;
      workspace_member?: boolean;
      subscription_required?: boolean;
      credential?: string;
      workspace_auth_session_shared?: boolean;
    };
  };
  billing_subscription: AssinaturaCobranca | null;
  payment_adjustments?: AjustePagamento[];
  latest_checkout: CheckoutTeste | null;
  latest_plan_change: MudancaPlano | null;
  latest_cancellation?: EventoCancelamento | null;
  reactivation?: ReativacaoComercial;
  preview_access?: AcessoPreviaConta;
  retention_policy?: PoliticaRetencao;
  support: {
    read_access_after_cancel: boolean;
    export_included: boolean;
    history_rows_included: number;
  };
};

type Instalacao = {
  id: string;
  external_id: string;
  account_login: string;
  access_state: string;
  plan_state: 'included' | 'plan_limited';
  missing_permissions: string[];
  repositories: number;
};

type Projeto = {
  id: string;
  name: string;
  default_branch: string;
  head_sha: string | null;
  sync_state: string;
  status: string;
  plan_state: 'included' | 'plan_limited';
  provider: string;
  installation_external_id: string;
  active_facts: number;
};

type Objetivo = {
  id: string;
  project_id?: string | null;
  title: string;
  state: string;
  version: number;
  priority: number;
  budget_amount: number;
  budget_currency: string;
};

type Mensagem = {
  id: string;
  seq?: number;
  role: 'user';
  body: string;
  created_at_unix: number;
};

type ContatoCliente = {
  id: string;
  display_name: string;
  email: string;
  channel: string;
};

type Cliente = {
  id: string;
  external_ref: string;
  display_name: string;
  contacts: ContatoCliente[];
};

type ProjecaoCriterio = {
  key: string;
  description: string;
  required: boolean;
  status: string;
  proof_state: string;
  proof_summary: string;
  linked_facts: Array<{ fact_type: string; fact_key: string; role: string; sha?: string | null }>;
};

type ProjecaoEntrega = {
  schema_version: number;
  client_outdated?: boolean;
  changed: true;
  goal_id: string;
  title: string;
  state: string;
  situation: string;
  version: number;
  revision: number;
  cursor: string;
  criteria: ProjecaoCriterio[];
  cost: { currency: string; budget: number; used: number; reserved: number; available: number };
  blocker?: string | null;
  next_action: string;
  commands: Array<{ id: string; kind: string; transition: string; label: string; expected_version: number }>;
  technical_summary: string;
  private_preview: { generator: string; send_allowed: false; text: string };
  sources: Array<{ key: string; kind: string; version: string; origin: string; digest_present: boolean }>;
  text_fallback: string;
};

type ProjecaoResposta = ProjecaoEntrega | { schema_version: number; changed: false; cursor: string };

type ResumoProjeto = {
  evaluation?: {
    check_state: string;
    next_action: string;
    missing: string[];
  };
};

type CustosObjetivo = {
  goal_state: string;
  period: {
    workspace_limit: number;
    workspace_used: number;
    workspace_reserved: number;
    workspace_available: number;
  };
  goal: {
    budget: number;
    used: number;
    reserved: number;
    available: number;
  };
};

type AlternativaDecisao = {
  key: string;
  label: string;
  summary: string;
  cost_delta_amount: number;
  currency: string;
  effect: string;
  consequence: string;
};

type DecisaoHumana = {
  id: string;
  kind: string;
  status: string;
  title: string;
  question: string;
  alternatives: AlternativaDecisao[];
  recommendation_key: string;
  affected_projects: Array<{ project_id: string; name: string; head_sha: string; status: string }>;
  evidence: {
    error?: string;
    step_seq?: number;
    step_action?: string;
    tool?: string | null;
    send_request_id?: string;
    recipient_id?: string;
    recipient_name?: string;
    recipient_channel?: string;
    recipient_destination?: string;
    exact_text?: string;
    media?: Array<{ kind: string; label: string; digest: string; source_key?: string }>;
    media_count?: number;
    environment?: string;
    purpose?: string;
  };
  cost_delta_amount: number;
  currency: string;
  refusal_effect: string;
  target: { type: string; id: string; version: number; revision: number; digest: string };
  goal_id?: string | null;
  plan_id?: string | null;
  valid_until: string;
  deferred_until?: string | null;
  response: {
    action: string;
    alternative_key: string;
    reason: string;
    version?: number | null;
    digest: string;
    responded_by_user_id?: string | null;
    responded_at?: string | null;
  };
  application_result: Record<string, unknown>;
  saved_rule_id?: string | null;
  version: number;
};


type PlanoPergunta = {
  key: string;
  kind: string;
  text: string;
};

type ExtracaoPlano = {
  outcome?: string;
  deadline?: string | null;
  projects?: string[];
  dependencies?: string[];
  max_cost?: { amount: number; currency: string };
  acceptance_criteria?: string[];
  observed_bug?: string | null;
  cause_hypotheses?: string[];
  ambiguities?: Array<{ marker: string; decision: string }>;
  reproduction_steps?: string[];
  report_expected_result?: string | null;
  required_proof?: string | null;
  transcription_confirmed?: boolean;
  questions?: PlanoPergunta[];
  source_title?: string;
};

type PlanoPasso = {
  id: string;
  seq: number;
  step_key: string;
  action: 'observe' | 'propose' | 'validate' | 'act' | 'verify' | 'wait';
  tool: string | null;
  target: string | null;
  expected_revision: string | null;
  max_units: number;
  required_evidence: string[];
  wait_condition: string | null;
  status: string;
  attempts: number;
  no_progress_count: number;
  result: Record<string, unknown>;
  last_error: string;
};

type InterrupcaoPlano = {
  kind?: string;
  reason?: string;
  resumed?: boolean;
  resume_reason?: string;
};

type Plano = {
  id: string;
  goal_id: string;
  model_invocation_id: string;
  revision: number;
  status: 'draft' | 'active' | 'paused' | 'completed' | 'cancelled' | 'superseded';
  intent: string;
  extraction: ExtracaoPlano;
  questions: PlanoPergunta[];
  cursor: Record<string, unknown>;
  activation_notes: Record<string, unknown>;
  tool_revisions: Record<string, number>;
  interruption: InterrupcaoPlano;
  cancelled_at: string | null;
  max_duration_ms: number;
  max_repetitions: number;
  created_at: string;
  updated_at: string;
  activated_at: string | null;
  completed_at: string | null;
  steps: PlanoPasso[];
};

type InvocacaoModelo = {
  id: string;
  goal_id: string;
  selected_model: string;
  provider: string;
  price_version: string;
  status: string;
  error_kind?: string | null;
  latency_ms?: number | null;
  estimated_cost_amount?: number | null;
  attempt: number;
  retry_of?: string | null;
  goal_version?: number | null;
  goal_revision?: number | null;
};

type DependenciaObjetivo = {
  predecessor_goal_id: string;
  dependent_goal_id: string;
  criterion_key: string;
  expected_revision: number;
  fact_scope: { signal_types?: string[]; project_ids?: string[] };
  release_condition: Record<string, unknown>;
  release_mode: 'wait_fix' | 'use_stable';
  revision_vector: Record<string, unknown>;
  status: string;
  version: number;
  created_at: string;
  updated_at: string;
};

type EventoDependencia = {
  predecessor_goal_id: string;
  dependent_goal_id: string;
  criterion_key: string;
  event_key: string;
  event_type: string;
  reason: string;
  payload: Record<string, unknown>;
  created_at: string;
};

type EvidenciaObjeto = {
  id: string;
  manifest_id: string;
  object_kind: 'technical_original' | 'client_media';
  artifact_format: string;
  file_name: string;
  media_type: string;
  size_bytes: number;
  sha256: string;
  state: string;
  available: boolean;
  sanitization_status: string;
  sanitization_report: Record<string, unknown>;
  created_at_unix: number;
  expires_at_unix: number;
  deleted_at_unix?: number | null;
};

type EvidenciaManifesto = {
  id: string;
  goal_id: string;
  criterion_key: string;
  repositories: string[];
  base_revision: string;
  tree_revision: string;
  environment: string;
  test_name: string;
  test_digest: string;
  test_result: string;
  output_summary: string;
  origin: string;
  clock_source: string;
  retention_days: number;
  assertions: Array<{ criterion_key: string; result: string; statement: string }>;
  sanitization_report: Record<string, unknown>;
  status: string;
  created_at_unix: number;
  objects: EvidenciaObjeto[];
};

type DependenciasObjetivo = {
  dependencies: DependenciaObjetivo[];
  events: EventoDependencia[];
};

type NovaDependenciaObjetivo = {
  predecessor_goal_id: string;
  criterion_key: string;
  release_mode: 'wait_fix' | 'use_stable';
};

type PreferenciasNotificacao = {
  timezone: string;
  quiet_start_local: string | null;
  quiet_end_local: string | null;
  summary_local_time: string;
  simultaneous_limit: number;
  pause_all: boolean;
};

type RotinaAgente = {
  id: string;
  routine_key: string;
  kind: string;
  schedule_kind: string;
  event_key: string | null;
  local_time: string | null;
  timezone: string;
  paused: boolean;
  silent_until: string | null;
  next_run_at: string | null;
  current_job_id: string | null;
  version: number;
};

type NotificacaoAgente = {
  id: string;
  cause_key: string;
  revision_key: string;
  kind: string;
  title: string;
  body: string;
  payload: { model_invocations?: number; deterministic?: boolean };
  state: string;
  created_at: string;
};

type ObjetivoPriorizado = {
  goal_id: string;
  project_id: string | null;
  title: string;
  state: string;
  priority: number;
  due_at: string | null;
  dependency_blocked: boolean;
  order: number;
  eligible: boolean;
  within_simultaneous_limit: boolean;
  reasons: string[];
};

type PriorizacaoObjetivos = {
  simultaneous_limit: number;
  active_plans: number;
  available_slots: number;
  goals: ObjetivoPriorizado[];
};

type EdicaoPasso = {
  id: string;
  action: PlanoPasso['action'];
  tool: string;
  target: string;
  wait_condition: string;
  max_units: number;
  required_evidence: string;
};

function cookie(name: string) {
  return document.cookie
    .split(';')
    .map((part) => part.trim())
    .find((part) => part.startsWith(`${name}=`))
    ?.slice(name.length + 1);
}

async function api<T>(path: string, init?: RequestInit): Promise<T> {
  const response = await fetch(path, init);
  if (!response.ok) {
    const detail = (await response.text()).trim();
    const error = new Error(detail || `${response.status}`) as Error & { status: number };
    error.status = response.status;
    throw error;
  }
  return (await response.json()) as T;
}

function mutacao(method: string, payload: unknown) {
  const csrf = cookie('fio_csrf');
  return {
    method,
    headers: {
      'content-type': 'application/json',
      ...(csrf ? { 'x-fio-csrf': csrf } : {}),
    },
    body: JSON.stringify(payload),
  } satisfies RequestInit;
}

function BlocoEntrega({
  objetivo,
  projecao,
  onTransicao,
}: {
  objetivo: Objetivo;
  projecao?: ProjecaoEntrega;
  onTransicao: (objetivo: Objetivo, tipo: 'resume' | 'cancel' | 'pause') => void;
}) {
  const [visao, setVisao] = useState<'tecnica' | 'privada'>('tecnica');
  if (!projecao) {
    return (
      <article className="mensagem sistema bloco-entrega">
        <strong>Objetivo registrado</strong>
        <p>{objetivo.title} · estado {objetivo.state} · projeção tipada ainda indisponível.</p>
      </article>
    );
  }
  const desatualizado = projecao.client_outdated === true || projecao.schema_version > 1;
  const comandosValidos = projecao.commands.filter((comando) => (
    comando.kind === 'goal_transition' && ['pause', 'resume', 'cancel'].includes(comando.transition)
  ));
  return (
    <article className="mensagem sistema bloco-entrega">
      <div className="sr-only" aria-live="polite">
        Entrega {projecao.title}: {projecao.situation}. Próxima ação: {projecao.next_action}.
      </div>
      <header className="bloco-topo">
        <div>
          <strong>{`Entrega · ${projecao.title}. `}</strong>
          <span>{projecao.situation} · revisão {projecao.revision} · versão {projecao.version}</span>
        </div>
        <span className="cursor-projecao">cursor {projecao.cursor.slice(0, 18)}…</span>
      </header>
      {desatualizado ? (
        <div className="aviso" role="status">
          <p>Cliente web desatualizado para este formato. Exibindo somente a alternativa textual segura.</p>
          <pre>{projecao.text_fallback}</pre>
        </div>
      ) : (
        <>
          <div className="visor-projecao" role="tablist" aria-label="Visão da projeção">
            <button type="button" role="tab" id={`aba-tecnica-${objetivo.id}`} aria-selected={visao === 'tecnica'} aria-controls={`painel-projecao-${objetivo.id}`} onClick={() => setVisao('tecnica')}>Visão técnica</button>
            <button type="button" role="tab" id={`aba-privada-${objetivo.id}`} aria-selected={visao === 'privada'} aria-controls={`painel-projecao-${objetivo.id}`} onClick={() => setVisao('privada')}>Resposta privada</button>
          </div>
          <div
            role="tabpanel"
            id={`painel-projecao-${objetivo.id}`}
            aria-labelledby={visao === 'tecnica' ? `aba-tecnica-${objetivo.id}` : `aba-privada-${objetivo.id}`}
          >
          {visao === 'tecnica' ? (
            <div className="visao-tecnica">
              <p>{projecao.technical_summary}</p>
              <dl className="custos">
                <div><dt>Custo interno</dt><dd>{projecao.cost.used} usado · {projecao.cost.reserved} reservado · {projecao.cost.available} disponível de {projecao.cost.budget} {projecao.cost.currency}</dd></div>
                <div><dt>Próxima ação</dt><dd>{projecao.next_action}</dd></div>
                {projecao.blocker ? <div><dt>Bloqueio</dt><dd>{projecao.blocker}</dd></div> : null}
              </dl>
              <ul className="criterios-projecao">
                {projecao.criteria.map((criterio) => {
                  const referencias = criterio.linked_facts
                    .map((fato) => `${fato.fact_key}${fato.sha ? `@${fato.sha.slice(0, 7)}` : ''}`)
                    .join(', ');
                  const descricaoAcessivel = [
                    `${criterio.key}.`,
                    `${criterio.status}.`,
                    criterio.description,
                    `${criterio.proof_summary}.`,
                    referencias ? `Referências: ${referencias}.` : '',
                  ].filter(Boolean).join(' ');
                  return (
                    <li key={criterio.key}>
                      <span className="sr-only">{descricaoAcessivel}</span>
                      <div aria-hidden="true">
                        <strong>{criterio.key}</strong> · <span className={`prova-${criterio.proof_state}`}>{criterio.status}</span>
                        <p>{criterio.description}</p>
                        <small>{criterio.proof_summary}</small>
                        {criterio.linked_facts.length > 0 && (
                          <small>Referências: {referencias}</small>
                        )}
                      </div>
                    </li>
                  );
                })}
              </ul>
            </div>
          ) : (
            <div className="resposta-privada">
              <span className="sr-only">
                {`Prévia em linguagem simples, não enviada. ${projecao.private_preview.text} Sem envio em M1. Gerador determinístico, sem logs, repositório, nomes internos, custos ou segredos.`}
              </span>
              <div aria-hidden="true">
                <strong>Prévia em linguagem simples — não enviada.</strong>
                <p>{projecao.private_preview.text}</p>
                <small>Sem envio em M1 · gerador determinístico · sem logs, repositório, nomes internos, custos ou segredos.</small>
              </div>
            </div>
          )}
          </div>
          {comandosValidos.length > 0 && (
            <div className="card-actions" aria-label="Comandos tipados da entrega">
              {comandosValidos.map((comando) => (
                <button key={comando.id} type="button" className={comando.transition === 'cancel' ? 'danger' : ''} onClick={() => onTransicao({ ...objetivo, version: comando.expected_version }, comando.transition as 'resume' | 'cancel' | 'pause')}>
                  {comando.label}
                </button>
              ))}
            </div>
          )}
          <details className="fontes-entrega">
            <summary>Inspecionar fontes (somente responsável autenticado)</summary>
            {projecao.sources.length === 0 ? <p>Nenhuma fonte versionada nesta revisão.</p> : (
              <ul>
                {projecao.sources.map((fonte) => (
                  <li key={fonte.key}>{fonte.key} · {fonte.kind} · versão {fonte.version} · origem {fonte.origin}{fonte.digest_present ? ' · digest registrado' : ''}</li>
                ))}
              </ul>
            )}
          </details>
          <details className="alternativa-textual">
            <summary>Alternativa textual</summary>
            <pre>{projecao.text_fallback}</pre>
          </details>
        </>
      )}
    </article>
  );
}

function erroLegivel(error: unknown, fallback: string) {
  if (!(error instanceof Error) || !error.message) return fallback;
  try {
    const parsed = JSON.parse(error.message) as { message?: string; error?: string };
    return parsed.message ?? parsed.error ?? fallback;
  } catch {
    return error.message.length < 180 ? error.message : fallback;
  }
}

function textoLista(valores?: string[]) {
  return valores?.length ? valores.join(', ') : 'não informado';
}

function resumoResultadoPasso(result: Record<string, unknown>) {
  const summary = typeof result.summary === 'string' ? result.summary : '';
  const kind = typeof result.kind === 'string' ? result.kind : '';
  const project = typeof result.project === 'string' ? result.project : '';
  return [kind, project, summary].filter(Boolean).join(' · ') || 'sem resultado ainda';
}

function erroInferencia(invocacao: InvocacaoModelo) {
  const kind = invocacao.error_kind || '';
  const mensagens: Record<string, string> = {
    invalid_plan: 'resposta inválida ou repetitiva contida antes de qualquer ação',
    output_truncated: 'saída truncada do modelo; nenhuma ação executada',
    model_mismatch: 'provedor trocou o modelo selecionado; execução recusada',
    model_unavailable: 'modelo selecionado indisponível; nenhum modelo substituto foi usado',
    executor_unavailable: 'executor Firecracker/KVM indisponível; não houve fallback no host',
    authorization_expired: 'autorização expirou antes do efeito',
    execution_error: 'falha de execução; resultado preservado para reconciliação',
  };
  return kind ? mensagens[kind] || `falha tipada ${kind}` : '';
}

function respostasAtivacao(notas: Record<string, unknown>) {
  const respostas = notas.question_answers;
  if (!respostas || typeof respostas !== 'object' || Array.isArray(respostas)) return [] as Array<[string, string]>;
  return Object.entries(respostas as Record<string, unknown>)
    .filter((entry): entry is [string, string] => typeof entry[1] === 'string' && entry[1].length > 0);
}

function edicaoInicial(plano: Plano) {
  return {
    intent: plano.intent,
    steps: plano.steps.map((passo) => ({
      id: passo.step_key,
      action: passo.action,
      tool: passo.tool ?? '',
      target: passo.target ?? '',
      wait_condition: passo.wait_condition ?? '',
      max_units: passo.max_units,
      required_evidence: passo.required_evidence.join(', '),
    })),
  };
}

function SecaoPlanoObjetivo({
  objetivo,
  planos,
  invocacoes,
  onMudou,
}: {
  objetivo: Objetivo;
  planos: Plano[];
  invocacoes: InvocacaoModelo[];
  onMudou: () => Promise<void>;
}) {
  const plano = planos[0];
  const invocacaoRecente = invocacoes[0];
  const invocacaoApta = invocacoes.find((invocacao) => invocacao.status === 'succeeded');
  const [modelo, setModelo] = useState('modelo-teste-v1');
  const [edicao, setEdicao] = useState<{ intent: string; steps: EdicaoPasso[] }>({ intent: '', steps: [] });
  const [reconhecePerguntas, setReconhecePerguntas] = useState(false);
  const [notaResolucao, setNotaResolucao] = useState('');
  const [respostasPerguntas, setRespostasPerguntas] = useState<Record<string, string>>({});
  const [duracaoMinutos, setDuracaoMinutos] = useState(15);
  const [repeticoes, setRepeticoes] = useState(3);
  const [motivoRetomada, setMotivoRetomada] = useState('condição externa confirmada pelo responsável');
  const [motivoCiclo, setMotivoCiclo] = useState('');
  const [erro, setErro] = useState('');
  const [ocupado, setOcupado] = useState('');

  useEffect(() => {
    if (!plano) return;
    setEdicao(edicaoInicial(plano));
    setDuracaoMinutos(Math.max(1, Math.round(plano.max_duration_ms / 60000)));
    setRepeticoes(plano.max_repetitions);
    setReconhecePerguntas(false);
    setNotaResolucao('');
    setRespostasPerguntas({});
    setMotivoCiclo('');
  }, [plano?.id, plano?.revision, plano?.status]);

  async function executar(rotulo: string, acao: () => Promise<void>) {
    setErro('');
    setOcupado(rotulo);
    try {
      await acao();
      await onMudou();
    } catch (error) {
      setErro(erroLegivel(error, 'A operação não foi concluída; nenhuma permissão foi ampliada.'));
    } finally {
      setOcupado('');
    }
  }

  async function criarInvocacao(retryOf?: string) {
    const selecionado = modelo.trim();
    if (!selecionado) {
      setErro('Escolha explicitamente o modelo antes de reservar a inferência.');
      return;
    }
    await executar('reservando inferência', async () => {
      await api(`/v1/goals/${objetivo.id}/model-invocations`, mutacao('POST', {
        idempotency_key: crypto.randomUUID(),
        selected_model: selecionado,
        retry_of: retryOf ?? null,
      }));
    });
  }

  async function criarPlano() {
    if (!invocacaoApta) return;
    await executar('criando rascunho', async () => {
      await api(`/v1/goals/${objetivo.id}/plans`, mutacao('POST', {
        idempotency_key: crypto.randomUUID(),
        model_invocation_id: invocacaoApta.id,
      }));
    });
  }

  function atualizarPasso(indice: number, campo: keyof EdicaoPasso, valor: string | number) {
    setEdicao((atual) => ({
      ...atual,
      steps: atual.steps.map((passo, posicao) => (posicao === indice ? { ...passo, [campo]: valor } : passo)),
    }));
  }

  async function salvarPlano() {
    if (!plano) return;
    const passos = edicao.steps.map((passo) => ({
      id: passo.id.trim(),
      action: passo.action,
      tool: passo.tool.trim() || null,
      target: passo.target.trim() || null,
      expected_revision: null,
      max_units: Math.max(0, Number(passo.max_units) || 0),
      required_evidence: passo.required_evidence.split(',').map((item) => item.trim()).filter(Boolean),
      wait_condition: passo.wait_condition.trim() || null,
    }));
    if (!edicao.intent.trim() || passos.length === 0 || passos.some((passo) => !passo.id)) {
      setErro('Informe a intenção e um identificador para cada passo antes de salvar.');
      return;
    }
    if (new Set(passos.map((passo) => passo.id)).size !== passos.length) {
      setErro('Os identificadores dos passos precisam ser únicos.');
      return;
    }
    await executar('salvando revisão', async () => {
      await api(`/v1/goal-plans/${plano.id}`, mutacao('PATCH', {
        expected_revision: plano.revision,
        intent: edicao.intent.trim(),
        steps: passos,
      }));
    });
  }

  async function ativarPlano() {
    if (!plano) return;
    if (!reconhecePerguntas) {
      setErro('Revise a extração, as ambiguidades e os limites antes de ativar.');
      return;
    }
    const pendente = plano.questions.find((pergunta) => !(respostasPerguntas[pergunta.key] || '').trim());
    if (pendente) {
      setErro(`Responda a pergunta essencial antes de ativar: ${pendente.text}`);
      return;
    }
    await executar('ativando plano', async () => {
      await api(`/v1/goal-plans/${plano.id}/activate`, mutacao('POST', {
        expected_revision: plano.revision,
        acknowledge_questions: reconhecePerguntas,
        question_answers: Object.fromEntries(plano.questions.map((pergunta) => [pergunta.key, (respostasPerguntas[pergunta.key] || '').trim()])),
        resolution_note: notaResolucao.trim(),
        max_duration_ms: Math.min(60, Math.max(1, duracaoMinutos)) * 60000,
        max_repetitions: Math.min(100, Math.max(1, repeticoes)),
      }));
    });
  }

  async function retomarPlano() {
    if (!plano) return;
    const interrompido = plano.status === 'paused';
    await executar(interrompido ? 'retomando plano' : 'retomando espera', async () => {
      await api(`/v1/goal-plans/${plano.id}/resume`, mutacao('POST', {
        expected_revision: plano.revision,
        reason: (interrompido ? motivoCiclo : motivoRetomada).trim() || 'decisão humana registrada na conversa',
      }));
    });
  }

  async function interromperPlano() {
    if (!plano) return;
    if (!motivoCiclo.trim()) {
      setErro('Registre o motivo antes de interromper o plano.');
      return;
    }
    await executar('interrompendo plano', async () => {
      await api(`/v1/goal-plans/${plano.id}/interrupt`, mutacao('POST', {
        expected_revision: plano.revision,
        reason: motivoCiclo.trim(),
      }));
    });
  }

  async function cancelarPlano() {
    if (!plano) return;
    if (!motivoCiclo.trim()) {
      setErro('Registre o motivo antes de cancelar o plano.');
      return;
    }
    await executar('cancelando plano', async () => {
      await api(`/v1/goal-plans/${plano.id}/cancel`, mutacao('POST', {
        expected_revision: plano.revision,
        reason: motivoCiclo.trim(),
      }));
    });
  }

  const esperando = plano?.status === 'active' && plano.cursor.cycle === 'wait';
  const interrompidoManual = Boolean(
    plano?.status === 'paused'
      && plano.interruption.kind === 'manual_interrupt'
      && plano.interruption.resumed !== true,
  );
  const cicloControlavel = Boolean(plano && ['active', 'paused'].includes(plano.status));
  const ultimaFalha = invocacoes.find((invocacao) => ['failed', 'uncertain', 'cancelled'].includes(invocacao.status));
  const podeCriarRascunho = Boolean(
    invocacaoApta
      && (!plano || (
        (plano.status === 'cancelled')
        || (
          ['completed', 'superseded'].includes(plano.status)
            && invocacaoApta.id !== plano.model_invocation_id
        )
      )),
  );

  return (
    <section className="plano-agente" aria-labelledby={`plano-titulo-${objetivo.id}`}>
      <div className="sr-only" aria-live="polite">
        {plano ? `Plano ${plano.status}, revisão ${plano.revision}.` : 'Nenhum plano assistido criado.'}
      </div>
      <header className="plano-topo">
        <div>
          <h3 id={`plano-titulo-${objetivo.id}`}>Plano assistido</h3>
          <span>{plano ? `${plano.status} · revisão ${plano.revision}` : 'inferência explícita antes da primeira proposta'}</span>
        </div>
      </header>
      {erro && plano?.status !== 'draft' && <p className="erro" role="alert">{erro}</p>}

      <div className="inferencia-controle">
        <label htmlFor={`modelo-${objetivo.id}`}>Modelo explícito</label>
        <div className="linha-controle">
          <input id={`modelo-${objetivo.id}`} value={modelo} onChange={(event) => setModelo(event.target.value)} />
          <button type="button" disabled={ocupado !== '' || ['cancelled', 'completed'].includes(objetivo.state)} onClick={() => criarInvocacao()}>
            {ocupado === 'reservando inferência' ? 'Reservando…' : 'Gerar inferência'}
          </button>
        </div>
        {invocacaoRecente ? (
          <p className="invocacao-estado">
            Inferência {invocacaoRecente.status} · {invocacaoRecente.selected_model} · tentativa {invocacaoRecente.attempt}
            {typeof invocacaoRecente.estimated_cost_amount === 'number' ? ` · custo ${invocacaoRecente.estimated_cost_amount}` : ''}
            {erroInferencia(invocacaoRecente) ? ` · ${erroInferencia(invocacaoRecente)}` : ''}
          </p>
        ) : <p className="invocacao-estado">Nenhuma inferência registrada neste objetivo.</p>}
        {ultimaFalha && (
          <button type="button" disabled={ocupado !== ''} onClick={() => criarInvocacao(ultimaFalha.id)}>
            Autorizar nova tentativa da inferência {ultimaFalha.attempt + 1}
          </button>
        )}
        {podeCriarRascunho && invocacaoApta && (
          <button type="button" className="primary" disabled={ocupado !== ''} onClick={criarPlano}>
            {ocupado === 'criando rascunho' ? 'Criando…' : 'Criar rascunho editável'}
          </button>
        )}
      </div>

      {plano && (
        <>
          <details className="extracao-plano" open={plano.status === 'draft'}>
            <summary>Extração e ambiguidades</summary>
            <dl>
              <div><dt>Resultado</dt><dd>{plano.extraction.outcome || 'não informado'}</dd></div>
              <div><dt>Prazo</dt><dd>{plano.extraction.deadline || 'não informado'}</dd></div>
              <div><dt>Projetos</dt><dd>{textoLista(plano.extraction.projects)}</dd></div>
              <div><dt>Dependências</dt><dd>{textoLista(plano.extraction.dependencies)}</dd></div>
              <div><dt>Custo máximo</dt><dd>{plano.extraction.max_cost ? `${plano.extraction.max_cost.amount} ${plano.extraction.max_cost.currency}` : 'não informado'}</dd></div>
              <div><dt>Critérios</dt><dd>{textoLista(plano.extraction.acceptance_criteria)}</dd></div>
              {plano.extraction.observed_bug ? <div><dt>Bug observado</dt><dd>{plano.extraction.observed_bug}</dd></div> : null}
              {plano.extraction.cause_hypotheses?.length ? <div><dt>Hipóteses</dt><dd>{plano.extraction.cause_hypotheses.join('; ')}</dd></div> : null}
              {plano.extraction.reproduction_steps?.length ? <div><dt>Passos para reproduzir</dt><dd>{plano.extraction.reproduction_steps.map((passo, indice) => `${indice + 1}. ${passo}`).join(' · ')}</dd></div> : null}
              {plano.extraction.report_expected_result ? <div><dt>Resultado esperado no relato</dt><dd>{plano.extraction.report_expected_result}</dd></div> : null}
              {plano.extraction.required_proof ? <div><dt>Prova exigida</dt><dd>{plano.extraction.required_proof}</dd></div> : null}
              {plano.extraction.transcription_confirmed ? <div><dt>Transcrição</dt><dd>confirmada antes do envio</dd></div> : null}
            </dl>
            {plano.questions.length > 0 ? (
              <div className="aviso" role="note">
                <strong>Decisão humana necessária antes da ativação.</strong>
                <ul>
                  {plano.questions.map((pergunta) => <li key={pergunta.key}>{pergunta.text}</li>)}
                </ul>
              </div>
            ) : <p>Nenhuma ambiguidade essencial detectada pelo extrator determinístico.</p>}
          </details>

          {plano.status === 'draft' ? (
            <div className="plano-editor">
              <label htmlFor={`intent-${plano.id}`}>Intenção do plano</label>
              <input id={`intent-${plano.id}`} value={edicao.intent} onChange={(event) => setEdicao({ ...edicao, intent: event.target.value })} />
              {edicao.steps.map((passo, indice) => (
                <fieldset className="passo-editor" key={`${plano.id}-${indice}`}>
                  <legend>Passo {indice + 1}</legend>
                  <div className="duo">
                    <label htmlFor={`passo-id-${plano.id}-${indice}`}>Identificador
                      <input id={`passo-id-${plano.id}-${indice}`} value={passo.id} onChange={(event) => atualizarPasso(indice, 'id', event.target.value)} />
                    </label>
                    <label htmlFor={`passo-action-${plano.id}-${indice}`}>Ação
                      <select id={`passo-action-${plano.id}-${indice}`} value={passo.action} onChange={(event) => atualizarPasso(indice, 'action', event.target.value)}>
                        {['observe', 'propose', 'validate', 'act', 'verify', 'wait'].map((acao) => <option key={acao} value={acao}>{acao}</option>)}
                      </select>
                    </label>
                  </div>
                  <div className="duo">
                    <label htmlFor={`passo-tool-${plano.id}-${indice}`}>Ferramenta
                      <input id={`passo-tool-${plano.id}-${indice}`} value={passo.tool} onChange={(event) => atualizarPasso(indice, 'tool', event.target.value)} placeholder="project.read ou vazio" />
                    </label>
                    <label htmlFor={`passo-target-${plano.id}-${indice}`}>Destino
                      <input id={`passo-target-${plano.id}-${indice}`} value={passo.target} onChange={(event) => atualizarPasso(indice, 'target', event.target.value)} />
                    </label>
                  </div>
                  <div className="duo">
                    <label htmlFor={`passo-units-${plano.id}-${indice}`}>Unidades máximas
                      <input id={`passo-units-${plano.id}-${indice}`} type="number" min="0" value={passo.max_units} onChange={(event) => atualizarPasso(indice, 'max_units', Number(event.target.value))} />
                    </label>
                    <label htmlFor={`passo-wait-${plano.id}-${indice}`}>Condição de espera
                      <input id={`passo-wait-${plano.id}-${indice}`} value={passo.wait_condition} onChange={(event) => atualizarPasso(indice, 'wait_condition', event.target.value)} />
                    </label>
                  </div>
                  <label htmlFor={`passo-evidence-${plano.id}-${indice}`}>Evidências exigidas, separadas por vírgula
                    <input id={`passo-evidence-${plano.id}-${indice}`} value={passo.required_evidence} onChange={(event) => atualizarPasso(indice, 'required_evidence', event.target.value)} />
                  </label>
                  <button type="button" className="danger" disabled={edicao.steps.length <= 1} onClick={() => setEdicao((atual) => ({ ...atual, steps: atual.steps.filter((_, posicao) => posicao !== indice) }))}>
                    Remover passo
                  </button>
                </fieldset>
              ))}
              <div className="card-actions">
                <button type="button" onClick={() => setEdicao((atual) => ({
                  ...atual,
                  steps: [...atual.steps, {
                    id: `passo-${crypto.randomUUID().slice(0, 8)}`,
                    action: 'observe',
                    tool: 'project.read',
                    target: 'projeto autorizado',
                    wait_condition: '',
                    max_units: 0,
                    required_evidence: 'evidência verificável',
                  }],
                }))}>Adicionar passo</button>
                <button type="button" className="primary" disabled={ocupado !== ''} onClick={salvarPlano}>{ocupado === 'salvando revisão' ? 'Salvando…' : `Salvar revisão ${plano.revision + 1}`}</button>
              </div>

              <div className="ativacao-plano">
                <label className="confirmacao">
                  <input type="checkbox" checked={reconhecePerguntas} onChange={(event) => setReconhecePerguntas(event.target.checked)} />
                  Revisei extração, ambiguidades, passos e limites.
                </label>
                {plano.questions.map((pergunta) => (
                  <label key={pergunta.key} htmlFor={`resposta-${plano.id}-${pergunta.key}`}>
                    {pergunta.text}
                    <textarea
                      id={`resposta-${plano.id}-${pergunta.key}`}
                      rows={2}
                      value={respostasPerguntas[pergunta.key] || ''}
                      onChange={(event) => setRespostasPerguntas((atual) => ({ ...atual, [pergunta.key]: event.target.value }))}
                      placeholder="Resposta essencial limitada a esta revisão do plano"
                    />
                  </label>
                ))}
                <label htmlFor={`resolucao-${plano.id}`}>Nota adicional de resolução</label>
                <textarea id={`resolucao-${plano.id}`} rows={2} value={notaResolucao} onChange={(event) => setNotaResolucao(event.target.value)} placeholder="Opcional; não substitui as respostas essenciais" />
                <div className="duo">
                  <label htmlFor={`duracao-${plano.id}`}>Duração máxima em minutos
                    <input id={`duracao-${plano.id}`} type="number" min="1" max="60" value={duracaoMinutos} onChange={(event) => setDuracaoMinutos(Number(event.target.value))} />
                  </label>
                  <label htmlFor={`repeticoes-${plano.id}`}>Repetições máximas por passo
                    <input id={`repeticoes-${plano.id}`} type="number" min="1" max="100" value={repeticoes} onChange={(event) => setRepeticoes(Number(event.target.value))} />
                  </label>
                </div>
                {erro && <p className="erro erro-contextual" role="alert">{erro}</p>}
                <button type="button" className="primary" disabled={ocupado !== ''} onClick={ativarPlano}>{ocupado === 'ativando plano' ? 'Ativando…' : 'Ativar plano revisado'}</button>
              </div>
            </div>
          ) : (
            <div className="execucao-plano">
              <dl>
                <div><dt>Cursor</dt><dd>{typeof plano.cursor.cycle === 'string' ? plano.cursor.cycle : 'inicial'} · passo {String(plano.cursor.seq ?? '—')} · revisão {plano.revision}</dd></div>
                <div><dt>Limites</dt><dd>{Math.round(plano.max_duration_ms / 60000)} min · até {plano.max_repetitions} repetições por passo</dd></div>
                {typeof plano.activation_notes.resolution_note === 'string' && plano.activation_notes.resolution_note && <div><dt>Resolução</dt><dd>{plano.activation_notes.resolution_note}</dd></div>}
                {respostasAtivacao(plano.activation_notes).map(([chave, resposta]) => (
                  <div key={chave}><dt>Resposta {chave}</dt><dd>{resposta}</dd></div>
                ))}
                {plano.interruption.reason && <div><dt>Interrupção/cancelamento</dt><dd>{plano.interruption.reason}{plano.interruption.resumed === true ? ' · retomado' : ''}</dd></div>}
              </dl>
              {cicloControlavel && (
                <div className="ciclo-vida-plano">
                  <label htmlFor={`ciclo-${plano.id}`}>Motivo da interrupção, retomada ou cancelamento</label>
                  <textarea id={`ciclo-${plano.id}`} rows={2} value={motivoCiclo} onChange={(event) => setMotivoCiclo(event.target.value)} />
                  <div className="card-actions">
                    {plano.status === 'active' && (
                      <button type="button" disabled={ocupado !== '' || !motivoCiclo.trim()} onClick={interromperPlano}>
                        {ocupado === 'interrompendo plano' ? 'Interrompendo…' : 'Interromper plano'}
                      </button>
                    )}
                    {interrompidoManual && (
                      <button type="button" className="primary" disabled={ocupado !== ''} onClick={retomarPlano}>
                        {ocupado === 'retomando plano' ? 'Retomando…' : 'Retomar plano interrompido'}
                      </button>
                    )}
                    <button type="button" className="danger" disabled={ocupado !== '' || !motivoCiclo.trim()} onClick={cancelarPlano}>
                      {ocupado === 'cancelando plano' ? 'Cancelando…' : 'Cancelar plano'}
                    </button>
                  </div>
                </div>
              )}
              {esperando && (
                <div className="retomada-espera">
                  <p className="aviso">Plano aguardando evento/decisão sem consumir inferência.</p>
                  <label htmlFor={`retomada-${plano.id}`}>Motivo da retomada</label>
                  <textarea id={`retomada-${plano.id}`} rows={2} value={motivoRetomada} onChange={(event) => setMotivoRetomada(event.target.value)} />
                  <button type="button" className="primary" disabled={ocupado !== ''} onClick={retomarPlano}>{ocupado === 'retomando espera' ? 'Retomando…' : 'Retomar espera autorizada'}</button>
                </div>
              )}
            </div>
          )}

          <ol className="passos-execucao" aria-label="Passos persistidos do plano">
            {plano.steps.map((passo) => (
              <li key={passo.id} className={`passo-${passo.status}`}>
                <strong>{passo.seq}. {passo.step_key}</strong>
                <span>{passo.action}{passo.tool ? ` · ${passo.tool}` : ''} · {passo.status} · tentativas {passo.attempts}</span>
                <small>{passo.last_error || resumoResultadoPasso(passo.result)}</small>
              </li>
            ))}
          </ol>
        </>
      )}
    </section>
  );
}

const areas: Array<{ id: Area; titulo: string; descricao: string }> = [
  { id: 'conversa', titulo: 'Conversa', descricao: 'Defina a entrega, os limites e o nível de autonomia.' },
  { id: 'projetos', titulo: 'Projetos', descricao: 'Acompanhe fontes, revisões e o próximo passo verificável.' },
  { id: 'decisoes', titulo: 'Decisões', descricao: 'Responda às escolhas que exigem escopo, custo ou permissão.' },
];

function CartaoDecisaoHumana({
  decisao,
  ocupado,
  erro,
  onResponder,
  onSalvarRegra,
}: {
  decisao: DecisaoHumana;
  ocupado: string;
  erro: string;
  onResponder: (decisao: DecisaoHumana, action: 'approve' | 'refuse' | 'defer', alternativeKey: string, motivo: string) => void;
  onSalvarRegra: (decisao: DecisaoHumana, regra: { project_id: string; approved_excerpt: string; rule_text: string; valid_hours: number }) => void;
}) {
  const [motivo, setMotivo] = useState('');
  const [regraAberta, setRegraAberta] = useState(false);
  const [regraProjeto, setRegraProjeto] = useState(decisao.affected_projects[0]?.project_id ?? '');
  const [regraTrecho, setRegraTrecho] = useState('');
  const [regraTexto, setRegraTexto] = useState('');
  const [regraHoras, setRegraHoras] = useState(24);
  const erroRef = useRef<HTMLParagraphElement>(null);
  useEffect(() => {
    if (!erro) return;
    erroRef.current?.focus();
    erroRef.current?.scrollIntoView({ block: 'nearest' });
  }, [erro]);
  const pendente = decisao.status === 'pending';
  const podeSalvarRegra = ['applied', 'refused'].includes(decisao.status) && !decisao.saved_rule_id;
  const recomendada = decisao.recommendation_key;
  return (
    <article className="card decisao-humana">
      <header>
        <h3>{decisao.title}</h3>
        <span>{decisao.status} · versão {decisao.version}</span>
      </header>
      <p>{decisao.question}</p>
      <dl className="custos">
        <div><dt>Custo estimado da decisão</dt><dd>{decisao.cost_delta_amount} {decisao.currency}</dd></div>
        <div><dt>Validade</dt><dd>{new Date(decisao.valid_until).toLocaleString('pt-BR')}</dd></div>
        <div><dt>Alvo</dt><dd>{decisao.target.type} · versão {decisao.target.version} · revisão {decisao.target.revision} · digest {decisao.target.digest.slice(0, 12)}</dd></div>
        {decisao.evidence.step_seq && <div><dt>Evidência</dt><dd>passo {decisao.evidence.step_seq} · {decisao.evidence.step_action} · {decisao.evidence.tool ?? 'sem ferramenta'} · {decisao.evidence.error}</dd></div>}
      </dl>
      {decisao.affected_projects.length > 0 && (
        <p>Projetos afetados: {decisao.affected_projects.map((projeto) => `${projeto.name}${projeto.head_sha ? `@${projeto.head_sha.slice(0, 8)}` : ' sem HEAD'}`).join(', ')}</p>
      )}
      <p><strong>Efeito da recusa:</strong> {decisao.refusal_effect}</p>
      {decisao.kind === 'send' && (
        <div className="envio-decisao">
          <p><strong>Permissão pontual de envio.</strong> Esta autorização vale somente para este destinatário, texto, mídia, ambiente e validade; não é decisão de escopo nem aceite do cliente.</p>
          <dl className="custos">
            <div><dt>Destinatário</dt><dd>{decisao.evidence.recipient_name} · {decisao.evidence.recipient_channel} · {decisao.evidence.recipient_destination}</dd></div>
            <div><dt>Ambiente</dt><dd>{decisao.evidence.environment}</dd></div>
            <div><dt>Finalidade</dt><dd>{decisao.evidence.purpose}</dd></div>
            <div><dt>Mídia</dt><dd>{decisao.evidence.media_count === 0 ? 'sem mídia' : `${decisao.evidence.media_count} referência(s) com digest`}</dd></div>
          </dl>
          {decisao.evidence.media && decisao.evidence.media.length > 0 && (
            <ul>
              {decisao.evidence.media.map((midia) => <li key={midia.digest}>{midia.kind} · {midia.label} · digest {midia.digest.slice(0, 12)}</li>)}
            </ul>
          )}
          <div>
            <strong>Texto exato</strong>
            <pre className="texto-envio">{decisao.evidence.exact_text}</pre>
          </div>
        </div>
      )}
      {pendente ? (
        <>
          <div className="decisao-alternativas">
            {decisao.alternatives.map((alternativa) => (
              <section className={alternativa.key === recomendada ? 'alternativa recomendada' : 'alternativa'} key={alternativa.key}>
                <h4>{alternativa.label}{alternativa.key === recomendada ? ' · recomendada' : ''}</h4>
                <p>{alternativa.summary}</p>
                <p>Custo adicional {alternativa.cost_delta_amount} {alternativa.currency}. {alternativa.consequence}</p>
                <button
                  type="button"
                  disabled={ocupado === decisao.id}
                  onClick={() => onResponder(decisao, 'approve', alternativa.key, motivo || 'aprovado pelo responsável no painel')}
                >
                  Aprovar: {alternativa.label}
                </button>
              </section>
            ))}
          </div>
          <label>
            Motivo da recusa ou observação da decisão
            <textarea value={motivo} onChange={(event) => setMotivo(event.target.value)} rows={2} maxLength={300} placeholder="Opcional para aprovar/adiar; obrigatório para recusar" />
          </label>
          <div className="card-actions">
            <button type="button" className="danger" disabled={!motivo.trim() || ocupado === decisao.id} onClick={() => onResponder(decisao, 'refuse', '', motivo)}>Recusar</button>
            <button type="button" disabled={ocupado === decisao.id} onClick={() => onResponder(decisao, 'defer', '', motivo || 'adiado pelo responsável no painel')}>Adiar 1 hora</button>
          </div>
          {erro && <p ref={erroRef} tabIndex={-1} className="erro" role="alert">{erro}</p>}
        </>
      ) : (
        <>
          <dl className="custos">
            <div><dt>Resposta</dt><dd>{decisao.response.action || decisao.status} {decisao.response.alternative_key ? `· ${decisao.response.alternative_key}` : ''}</dd></div>
            {decisao.response.version && <div><dt>Versão respondida</dt><dd>{decisao.response.version}</dd></div>}
            {decisao.response.reason && <div><dt>Motivo</dt><dd>{decisao.response.reason}</dd></div>}
            {decisao.response.digest && <div><dt>Digest da resposta</dt><dd>{decisao.response.digest.slice(0, 16)}</dd></div>}
            {decisao.deferred_until && <div><dt>Adiada até</dt><dd>{new Date(decisao.deferred_until).toLocaleString('pt-BR')}</dd></div>}
            {decisao.saved_rule_id && <div><dt>Regra delimitada</dt><dd>salva separadamente · {decisao.saved_rule_id.slice(0, 8)}</dd></div>}
          </dl>
          {podeSalvarRegra && !regraAberta && (
            <div className="card-actions">
              <button type="button" onClick={() => {
                setRegraTrecho(decisao.response.reason || decisao.question);
                setRegraAberta(true);
              }}>Salvar regra delimitada</button>
            </div>
          )}
          {podeSalvarRegra && regraAberta && (
            <form className="regra-delimitada" onSubmit={(event) => {
              event.preventDefault();
              onSalvarRegra(decisao, {
                project_id: regraProjeto,
                approved_excerpt: regraTrecho,
                rule_text: regraTexto,
                valid_hours: regraHoras,
              });
            }}>
              <p>Esta regra é separada do aceite pontual: ela não altera a resposta já registrada, mas pode orientar inferências futuras somente neste projeto/objetivo até a validade.</p>
              {decisao.affected_projects.length > 1 ? (
                <label>Projeto da regra
                  <select value={regraProjeto} onChange={(event) => setRegraProjeto(event.target.value)}>
                    {decisao.affected_projects.map((projeto) => <option key={projeto.project_id} value={projeto.project_id}>{projeto.name}</option>)}
                  </select>
                </label>
              ) : <p>Projeto da regra: {decisao.affected_projects[0]?.name}</p>}
              <label>Trecho aprovado usado como referência
                <textarea rows={2} maxLength={400} value={regraTrecho} onChange={(event) => setRegraTrecho(event.target.value)} required />
              </label>
              <label>Regra delimitada
                <textarea rows={2} maxLength={300} value={regraTexto} onChange={(event) => setRegraTexto(event.target.value)} placeholder="Ex.: neste projeto, cancelar plano quando o check nomeado falhar" required />
              </label>
              <label>Validade em horas
                <input type="number" min={1} max={168} value={regraHoras} onChange={(event) => setRegraHoras(Number(event.target.value))} required />
              </label>
              <div className="card-actions">
                <button type="submit" disabled={!regraProjeto || !regraTrecho.trim() || !regraTexto.trim() || ocupado === decisao.id}>Salvar regra separadamente</button>
                <button type="button" onClick={() => setRegraAberta(false)}>Cancelar</button>
              </div>
            </form>
          )}
        </>
      )}
    </article>
  );
}

function FormularioEnvioTeste({
  objetivos,
  clientes,
  ocupado,
  erro,
  onCriar,
}: {
  objetivos: Objetivo[];
  clientes: Cliente[];
  ocupado: boolean;
  erro: string;
  onCriar: (entrada: { goal_id: string; project_id: string; client_id: string; recipient_id: string; purpose: string; exact_text: string; media: Array<{ kind: string; label: string; digest: string; source_key: string }> }) => void;
}) {
  const objetivosElegiveis = objetivos.filter((objetivo) => objetivo.project_id);
  const [goalId, setGoalId] = useState('');
  const [clientId, setClientId] = useState('');
  const [recipientId, setRecipientId] = useState('');
  const [purpose, setPurpose] = useState('delivery_update');
  const [exactText, setExactText] = useState('');
  const [mediaLabel, setMediaLabel] = useState('');
  const [mediaDigest, setMediaDigest] = useState('');
  const erroRef = useRef<HTMLParagraphElement>(null);
  useEffect(() => {
    if (!erro) return;
    erroRef.current?.focus();
    erroRef.current?.scrollIntoView({ block: 'nearest' });
  }, [erro]);
  const objetivo = objetivosElegiveis.find((item) => item.id === goalId) ?? objetivosElegiveis[0];
  const cliente = clientes.find((item) => item.id === clientId) ?? clientes[0];
  const contato = cliente?.contacts.find((item) => item.id === recipientId) ?? cliente?.contacts[0];
  if (!objetivo || !cliente || !contato) return null;
  const media = mediaLabel.trim() && mediaDigest.trim()
    ? [{ kind: 'reference', label: mediaLabel.trim(), digest: mediaDigest.trim().toLowerCase(), source_key: 'painel' }]
    : [];
  return (
    <form className="card preparar-envio" onSubmit={(event) => {
      event.preventDefault();
      onCriar({
        goal_id: objetivo.id,
        project_id: objetivo.project_id || '',
        client_id: cliente.id,
        recipient_id: contato.id,
        purpose,
        exact_text: exactText,
        media,
      });
    }}>
      <h3>Preparar envio em modo teste</h3>
      <p>O rascunho não é enviado aqui. Ele cria uma decisão separada com destinatário, texto, mídia, ambiente, custo e validade.</p>
      <label>Objetivo
        <select value={objetivo.id} onChange={(event) => setGoalId(event.target.value)}>
          {objetivosElegiveis.map((item) => <option key={item.id} value={item.id}>{item.title}</option>)}
        </select>
      </label>
      <label>Cliente
        <select value={cliente.id} onChange={(event) => { setClientId(event.target.value); setRecipientId(''); }}>
          {clientes.map((item) => <option key={item.id} value={item.id}>{item.display_name}</option>)}
        </select>
      </label>
      <label>Destinatário verificado
        <select value={contato.id} onChange={(event) => setRecipientId(event.target.value)}>
          {cliente.contacts.map((item) => <option key={item.id} value={item.id}>{item.display_name} · {item.email}</option>)}
        </select>
      </label>
      <label>Finalidade
        <input value={purpose} maxLength={120} onChange={(event) => setPurpose(event.target.value)} />
      </label>
      <label>Texto exato
        <textarea rows={3} maxLength={2000} value={exactText} onChange={(event) => setExactText(event.target.value)} required />
      </label>
      <label>Mídia opcional: rótulo da referência
        <input value={mediaLabel} maxLength={120} onChange={(event) => setMediaLabel(event.target.value)} placeholder="vazio = sem mídia" />
      </label>
      {mediaLabel.trim() && (
        <label>Digest SHA-256 da mídia
          <input value={mediaDigest} minLength={64} maxLength={64} pattern="[0-9a-fA-F]{64}" onChange={(event) => setMediaDigest(event.target.value)} required={mediaLabel.trim().length > 0} />
        </label>
      )}
      <button type="submit" disabled={ocupado || !exactText.trim()}>Criar decisão de envio</button>
      {erro && <p ref={erroRef} tabIndex={-1} className="erro" role="alert">{erro}</p>}
    </form>
  );
}

function SecaoDependenciasObjetivo({
  objetivo,
  objetivos,
  dependencias,
  projecoes,
  ocupado,
  onCriar,
}: {
  objetivo: Objetivo;
  objetivos: Objetivo[];
  dependencias?: DependenciasObjetivo;
  projecoes: Record<string, ProjecaoEntrega>;
  ocupado: boolean;
  onCriar: (dependentGoalId: string, entrada: NovaDependenciaObjetivo) => Promise<boolean>;
}) {
  const [predecessorId, setPredecessorId] = useState('');
  const [criterionKey, setCriterionKey] = useState('c1');
  const [releaseMode, setReleaseMode] = useState<'wait_fix' | 'use_stable'>('wait_fix');
  const terminais = ['succeeded', 'failed', 'cancelled'];
  const candidatos = objetivos.filter((item) => item.id !== objetivo.id && !terminais.includes(item.state));
  const predecessor = candidatos.find((item) => item.id === predecessorId) ?? candidatos[0];
  const criterios = predecessor ? projecoes[predecessor.id]?.criteria ?? [] : [];
  const criterioOptions = criterios.length > 0 ? criterios : [{ key: 'c1', description: 'critério principal informado na criação', required: true, status: '', proof_state: '', proof_summary: '', linked_facts: [] }];
  const criterioValido = criterioOptions.some((criterio) => criterio.key === criterionKey) ? criterionKey : criterioOptions[0]?.key ?? 'c1';
  const tituloObjetivo = (id: string) => objetivos.find((item) => item.id === id)?.title ?? `${id.slice(0, 8)}…`;
  const vinculos = dependencias?.dependencies ?? [];
  const eventos = dependencias?.events ?? [];
  return (
    <details className="dependencias-objetivo">
      <summary>Dependências entre projetos</summary>
      <p>Escolha explícita do dono. Aguardar correção mantém/retém a entrega em espera; usar estável preserva a entrega atual e registra a correção para a próxima.</p>
      {vinculos.length > 0 ? (
        <ul className="lista-dependencias">
          {vinculos.map((vinculo) => (
            <li key={`${vinculo.predecessor_goal_id}-${vinculo.dependent_goal_id}-${vinculo.criterion_key}`}>
              <strong>{tituloObjetivo(vinculo.predecessor_goal_id)}</strong> → <strong>{tituloObjetivo(vinculo.dependent_goal_id)}</strong>
              <span> · critério {vinculo.criterion_key}, revisão {vinculo.expected_revision}, {vinculo.release_mode === 'wait_fix' ? 'aguardar correção' : 'usar estável'}, {vinculo.status}</span>
            </li>
          ))}
        </ul>
      ) : <p>Nenhum vínculo registrado para este objetivo.</p>}
      {eventos.length > 0 && (
        <ul className="eventos-dependencias">
          {eventos.slice(-4).map((evento) => (
            <li key={`${evento.event_key}-${evento.event_type}`}><strong>{evento.event_type}</strong> · {evento.reason}</li>
          ))}
        </ul>
      )}
      {candidatos.length === 0 ? <p>É preciso ter outro objetivo ativo no mesmo espaço para criar uma dependência.</p> : (
        <form onSubmit={async (event) => {
          event.preventDefault();
          if (!predecessor) return;
          const criado = await onCriar(objetivo.id, {
            predecessor_goal_id: predecessor.id,
            criterion_key: criterioValido,
            release_mode: releaseMode,
          });
          if (criado) {
            setPredecessorId('');
            setCriterionKey('c1');
            setReleaseMode('wait_fix');
          }
        }}>
          <label>Objetivo predecessor
            <select value={predecessor?.id ?? ''} onChange={(event) => { setPredecessorId(event.target.value); setCriterionKey('c1'); }}>
              {candidatos.map((item) => <option key={item.id} value={item.id}>{item.title} · {item.state}</option>)}
            </select>
          </label>
          <label>Critério que libera a dependência
            <select value={criterioValido} onChange={(event) => setCriterionKey(event.target.value)}>
              {criterioOptions.map((criterio) => <option key={criterio.key} value={criterio.key}>{criterio.key} · {criterio.description}</option>)}
            </select>
          </label>
          <fieldset>
            <legend>Escolha para esta entrega</legend>
            <label><input type="radio" checked={releaseMode === 'wait_fix'} onChange={() => setReleaseMode('wait_fix')} /> Aguardar correção</label>
            <label><input type="radio" checked={releaseMode === 'use_stable'} onChange={() => setReleaseMode('use_stable')} /> Usar versão estável nesta entrega</label>
          </fieldset>
          <p className="dependencia-escolha">
            {releaseMode === 'wait_fix'
              ? 'Se o objetivo estiver pronto, o servidor o coloca em espera; somente prova exata e elegível retoma.'
              : 'Se estiver esperando essa dependência, o servidor sai da espera uma vez e preserva a versão atual.'}
          </p>
          <button type="submit" disabled={ocupado || !predecessor}>Registrar escolha do dono</button>
        </form>
      )}
    </details>
  );
}


function SecaoEvidenciasObjetivo({ manifestos, ocupado, onMudou }: { manifestos: EvidenciaManifesto[]; ocupado: boolean; onMudou: () => void }) {
  const [links, setLinks] = useState<Record<string, string>>({});
  const [erro, setErro] = useState('');
  async function criarLink(objeto: EvidenciaObjeto) {
    setErro('');
    try {
      const resposta = await api<{ path: string }>(
        `/v1/evidence-objects/${objeto.id}/links`,
        mutacao('POST', { ttl_seconds: 900 }),
      );
      setLinks((atuais) => ({ ...atuais, [objeto.id]: resposta.path }));
      onMudou();
    } catch (error) {
      setErro((error as Error).message || 'não foi possível criar o link curto');
    }
  }
  if (manifestos.length === 0) return null;
  return (
    <details className="evidencias-objetivo">
      <summary>Evidências por revisão ({manifestos.length})</summary>
      {erro && <p className="erro" role="alert">{erro}</p>}
      {manifestos.map((manifesto) => (
        <article className="evidencia-manifesto" key={manifesto.id}>
          <header>
            <strong>{manifesto.test_name}</strong>
            <span>{manifesto.origin} · {manifesto.test_result} · {manifesto.status} · critério {manifesto.criterion_key}</span>
          </header>
          <dl>
            <div><dt>Revisões</dt><dd>base {manifesto.base_revision.slice(0, 12)} → árvore {manifesto.tree_revision.slice(0, 12)}</dd></div>
            <div><dt>Ambiente</dt><dd>{manifesto.environment} · relógio {manifesto.clock_source}</dd></div>
            <div><dt>Digest do teste</dt><dd>{manifesto.test_digest.slice(0, 16)}…</dd></div>
            <div><dt>Retenção</dt><dd>{manifesto.retention_days} dia(s)</dd></div>
            <div><dt>Saída</dt><dd>{manifesto.output_summary}</dd></div>
          </dl>
          {manifesto.assertions.length > 0 && (
            <ul className="assertions">
              {manifesto.assertions.map((assertion, indice) => <li key={`${manifesto.id}-${indice}`}><strong>{assertion.result}</strong> · {assertion.criterion_key}: {assertion.statement}</li>)}
            </ul>
          )}
          <ul className="lista-evidencias">
            {manifesto.objects.map((objeto) => {
              const expirado = objeto.expires_at_unix * 1000 <= Date.now();
              return (
                <li key={objeto.id}>
                  <strong>{objeto.file_name}</strong> · {objeto.object_kind === 'client_media' ? 'mídia saneada para cliente' : 'original técnico interno'} · {objeto.state}
                  <br />
                  <small>
                    {objeto.artifact_format} · {Math.ceil(objeto.size_bytes / 1024)} KiB · sha256 {objeto.sha256.slice(0, 12)}… · sanitização {objeto.sanitization_status}
                    {' · '}expira {new Date(objeto.expires_at_unix * 1000).toLocaleString('pt-BR')}
                  </small>
                  {!objeto.available || expirado ? (
                    <p className="aviso">Objeto indisponível/expirado; a interface não afirma que a mídia continua acessível.</p>
                  ) : links[objeto.id] ? (
                    <p><a href={links[objeto.id]} target="_blank" rel="noreferrer">Abrir objeto autorizado</a> <small>link curto, sessão e espaço continuam obrigatórios</small></p>
                  ) : (
                    <button type="button" disabled={ocupado} onClick={() => void criarLink(objeto)}>Criar link curto</button>
                  )}
                </li>
              );
            })}
          </ul>
        </article>
      ))}
    </details>
  );
}

function SecaoRotinasNotificacoes({
  preferencias,
  rotinas,
  notificacoes,
  ocupado,
  onSalvarPreferencias,
  onCriarRotina,
  onAcaoRotina,
}: {
  preferencias?: PreferenciasNotificacao;
  rotinas: RotinaAgente[];
  notificacoes: NotificacaoAgente[];
  ocupado: boolean;
  onSalvarPreferencias: (entrada: PreferenciasNotificacao) => Promise<boolean>;
  onCriarRotina: (entrada: { routine_key: string; kind: string; schedule_kind: string; event_key?: string; local_time?: string; timezone: string }) => Promise<boolean>;
  onAcaoRotina: (rotina: RotinaAgente, acao: 'pause' | 'resume' | 'silence') => Promise<boolean>;
}) {
  const [form, setForm] = useState<PreferenciasNotificacao>(preferencias ?? {
    timezone: 'UTC',
    quiet_start_local: null,
    quiet_end_local: null,
    summary_local_time: '09:00',
    simultaneous_limit: 2,
    pause_all: false,
  });
  const preferenciasEditadas = useRef(false);
  const atualizarPreferencias = (patch: Partial<PreferenciasNotificacao>) => {
    preferenciasEditadas.current = true;
    setForm((atual) => ({ ...atual, ...patch }));
  };
  const [rotinaForm, setRotinaForm] = useState({
    routine_key: 'resumo-projetos',
    kind: 'project_summary',
    schedule_kind: 'local_time',
    event_key: 'goal_changed',
    local_time: '09:00',
    timezone: preferencias?.timezone ?? 'UTC',
  });
  useEffect(() => {
    if (preferencias && !preferenciasEditadas.current) {
      setForm(preferencias);
    }
  }, [preferencias]);
  return (
    <details className="rotinas-notificacoes" open={notificacoes.length > 0}>
      <summary>Rotinas, silêncio e resumos determinísticos</summary>
      <p>Rotinas não chamam modelo enquanto esperam. Cada aviso é deduplicado por causa e revisão; a lista abaixo é interna ao espaço, não envio ao cliente.</p>
      <form className="preferencias-form" onSubmit={async (event) => {
        event.preventDefault();
        if (await onSalvarPreferencias(form)) preferenciasEditadas.current = false;
      }}>
        <div className="duo">
          <label>Fuso local<input value={form.timezone} onChange={(event) => atualizarPreferencias({ timezone: event.target.value })} placeholder="America/Sao_Paulo" /></label>
          <label>Horário do resumo<input type="time" value={form.summary_local_time} onChange={(event) => atualizarPreferencias({ summary_local_time: event.target.value })} /></label>
          <label>Silêncio inicial<input type="time" value={form.quiet_start_local ?? ''} onChange={(event) => atualizarPreferencias({ quiet_start_local: event.target.value || null })} /></label>
          <label>Silêncio final<input type="time" value={form.quiet_end_local ?? ''} onChange={(event) => atualizarPreferencias({ quiet_end_local: event.target.value || null })} /></label>
          <label>Limite simultâneo<input type="number" min={1} max={20} value={form.simultaneous_limit} onChange={(event) => atualizarPreferencias({ simultaneous_limit: Number(event.target.value) })} /></label>
          <label className="rotina-check"><input type="checkbox" checked={form.pause_all} onChange={(event) => atualizarPreferencias({ pause_all: event.target.checked })} /> Pausa total</label>
        </div>
        <small>Deixe início e fim do silêncio vazios para desativar o período de quietude.</small>
        <button type="submit" disabled={ocupado}>Salvar preferências</button>
      </form>
      <form className="rotina-form" onSubmit={async (event) => {
        event.preventDefault();
        if (await onCriarRotina(rotinaForm)) return;
      }}>
        <div className="duo">
          <label>Chave<input value={rotinaForm.routine_key} onChange={(event) => setRotinaForm({ ...rotinaForm, routine_key: event.target.value })} /></label>
          <label>Tipo
            <select value={rotinaForm.kind} onChange={(event) => setRotinaForm({ ...rotinaForm, kind: event.target.value })}>
              <option value="project_summary">Resumo de projetos</option>
              <option value="pending_third_party">Pendências de terceiros</option>
              <option value="client_followup">Retornos devidos</option>
            </select>
          </label>
          <label>Agendamento
            <select value={rotinaForm.schedule_kind} onChange={(event) => setRotinaForm({ ...rotinaForm, schedule_kind: event.target.value })}>
              <option value="local_time">Horário local</option>
              <option value="event">Evento persistido</option>
            </select>
          </label>
          {rotinaForm.schedule_kind === 'event' ? (
            <label>Evento
              <select value={rotinaForm.event_key} onChange={(event) => setRotinaForm({ ...rotinaForm, event_key: event.target.value })}>
                <option value="goal_changed">Objetivo alterado</option>
                <option value="goal_waiting">Objetivo passou a esperar</option>
                <option value="decision_requested">Decisão solicitada</option>
                <option value="dependency_released">Dependência liberada</option>
              </select>
            </label>
          ) : (
            <label>Horário local<input type="time" value={rotinaForm.local_time} onChange={(event) => setRotinaForm({ ...rotinaForm, local_time: event.target.value })} /></label>
          )}
          <label>Fuso da rotina<input value={rotinaForm.timezone} onChange={(event) => setRotinaForm({ ...rotinaForm, timezone: event.target.value })} /></label>
        </div>
        <button type="submit" disabled={ocupado || !rotinaForm.routine_key.trim()}>{rotinaForm.schedule_kind === 'event' ? 'Criar rotina por evento' : 'Criar rotina local'}</button>
      </form>
      {rotinas.length > 0 && (
        <ul className="lista-rotinas">
          {rotinas.map((rotina) => (
            <li key={rotina.id}>
              <strong>{rotina.routine_key}</strong> · {rotina.kind} · {rotina.schedule_kind === 'event' ? `evento ${rotina.event_key ?? ''}` : rotina.local_time} em {rotina.timezone}<br />
              <small>{rotina.next_run_at ? `próxima execução ${new Date(rotina.next_run_at).toLocaleString('pt-BR')}` : 'aguardando evento persistido'} · versão {rotina.version}{rotina.paused ? ' · pausada' : ''}{rotina.silent_until ? ' · silenciada' : ''}</small>
              <span className="card-actions">
                {!rotina.paused && <button type="button" disabled={ocupado} onClick={() => void onAcaoRotina(rotina, 'pause')}>Pausar</button>}
                {rotina.paused && <button type="button" disabled={ocupado} onClick={() => void onAcaoRotina(rotina, 'resume')}>Retomar</button>}
                <button type="button" disabled={ocupado} onClick={() => void onAcaoRotina(rotina, 'silence')}>Silenciar por 1h</button>
              </span>
            </li>
          ))}
        </ul>
      )}
      {notificacoes.length > 0 ? (
        <ul className="lista-notificacoes">
          {notificacoes.slice(0, 8).map((notificacao) => (
            <li key={notificacao.id}>
              <strong>{notificacao.title}</strong> · {notificacao.kind}<br />
              <span>{notificacao.body}</span><br />
              <small>causa {notificacao.cause_key} · revisão {notificacao.revision_key} · inferências {notificacao.payload.model_invocations ?? 0}</small>
            </li>
          ))}
        </ul>
      ) : <p className="empty"><strong>Nenhum resumo publicado ainda.</strong><span>A rotina aparece aqui somente no horário permitido e sem consulta periódica ao modelo.</span></p>}
    </details>
  );
}

function SecaoPrioridadeObjetivos({ priorizacao }: { priorizacao?: PriorizacaoObjetivos }) {
  if (!priorizacao || priorizacao.goals.length === 0) return null;
  return (
    <details className="prioridade-objetivos">
      <summary>Ordem determinística de trabalho</summary>
      <p>Dependências bloqueiam primeiro a fila; prioridade declarada, prazo e idade ordenam o restante, com alternância entre projetos para evitar inanição. Limite simultâneo: {priorizacao.simultaneous_limit}; vagas agora: {priorizacao.available_slots}.</p>
      <ol>
        {priorizacao.goals.slice(0, 8).map((objetivo) => (
          <li key={objetivo.goal_id}>
            <strong>{objetivo.title}</strong> · {objetivo.state} · prioridade {objetivo.priority}
            {objetivo.dependency_blocked ? ' · bloqueado por dependência' : objetivo.within_simultaneous_limit ? ' · dentro do limite' : ' · fora do limite simultâneo'}
            <br /><small>{objetivo.due_at ? `prazo ${new Date(objetivo.due_at).toLocaleString('pt-BR')}` : 'sem prazo'} · {objetivo.reasons.join(', ')}</small>
          </li>
        ))}
      </ol>
    </details>
  );
}

function PortalCobrancaTeste({ token }: { token: string }) {
  const [portal, setPortal] = useState<PortalCobrancaTesteDados | null>(null);
  const [estado, setEstado] = useState<'carregando' | 'erro' | 'expirado' | 'pronto'>('carregando');
  const [confirmar, setConfirmar] = useState(false);
  const [confirmarReversao, setConfirmarReversao] = useState(false);
  const [ocupado, setOcupado] = useState(false);
  const [erro, setErro] = useState('');

  async function carregar() {
    try {
      const dados = await api<PortalCobrancaTesteDados>(`/v1/billing-test-portal?token=${encodeURIComponent(token)}`);
      if (dados.session_state === 'expired') {
        setPortal(null);
        setEstado('expirado');
      } else {
        setPortal(dados);
        setEstado('pronto');
      }
    } catch (error) {
      setEstado((error as Error & { status?: number }).status === 410 ? 'expirado' : 'erro');
    }
  }

  useEffect(() => {
    void carregar();
  }, []);

  useEffect(() => {
    if (confirmar) document.getElementById('portal-confirmar-cancelamento')?.focus();
  }, [confirmar]);

  useEffect(() => {
    if (confirmarReversao) document.getElementById('portal-confirmar-reversao')?.focus();
  }, [confirmarReversao]);

  async function cancelar() {
    setErro('');
    setOcupado(true);
    try {
      const response = await fetch('/v1/billing-test-portal/cancel', {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ token }),
      });
      if (!response.ok) throw new Error(await response.text());
      setConfirmar(false);
      await carregar();
    } catch {
      setErro('Não foi possível cancelar a renovação neste portal; nenhum outro cliente foi alterado.');
    } finally {
      setOcupado(false);
    }
  }

  async function reverter() {
    setErro('');
    setOcupado(true);
    try {
      const response = await fetch('/v1/billing-test-portal/reverse-cancellation', {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ token }),
      });
      if (!response.ok) throw new Error(await response.text());
      setConfirmarReversao(false);
      await carregar();
    } catch {
      setErro('Não foi possível reverter o cancelamento neste portal; o estado anterior foi preservado.');
    } finally {
      setOcupado(false);
    }
  }

  const dataLocal = (data: string) => new Date(`${data}T00:00:00`).toLocaleDateString('pt-BR');
  const rotuloAcesso = (estadoAcesso: string) => ({ active: 'ativa', read_only: 'somente leitura', suspended: 'suspensa', cancelled: 'cancelada', expired: 'vencida', trialing: 'avaliação' } as Record<string, string>)[estadoAcesso] ?? estadoAcesso;
  return (
    <main className="app portal-cobranca-teste">
      <header className="topo">
        <div><h1>Portal de cobrança de teste</h1><p>Provedor test-local · sessão curta · nenhum cartão é armazenado.</p></div>
      </header>
      {estado === 'carregando' && <p>Verificando portal…</p>}
      {estado === 'expirado' && <div className="empty"><strong>Portal expirado.</strong><span>Peça ao responsável pelo espaço uma nova sessão de portal; este link não concede mais acesso.</span></div>}
      {estado === 'erro' && <div className="empty"><strong>Portal inválido.</strong><span>O token não corresponde a uma sessão ativa do provedor de teste.</span></div>}
      {estado === 'pronto' && portal && (
        <section className="panel" aria-label="Assinatura no portal de teste">
          <h2>Assinatura de teste</h2>
          {portal.subscription ? (
            <>
              <p>{portal.subscription.plan_key} · {portal.subscription.status === 'active' ? 'ativa' : portal.subscription.status === 'past_due' ? 'pagamento pendente' : portal.subscription.status === 'closed' ? 'encerrada' : 'cancelada'} · {(portal.subscription.amount_minor / 100).toLocaleString('pt-BR', { style: 'currency', currency: portal.subscription.currency })} / {portal.subscription.periodicity === 'monthly' ? 'mês' : 'período'}</p>
              {portal.subscription.status !== 'closed' && portal.subscription.cancel_effective_date && <p>Renovação cancelada; {portal.subscription.cancellation_reversal_available ? 'o acesso confirmado continua até' : 'o período confirmado terminou em'} {dataLocal(portal.subscription.cancel_effective_date)}.</p>}
              {portal.subscription.closure_effective_date && <p>Assinatura encerrada pelo provedor de teste com vigência registrada em {dataLocal(portal.subscription.closure_effective_date)}; períodos e ajustes não foram reescritos.</p>}
              {portal.latest_cancellation?.reversal && <p><small>Cancelamento de {dataLocal(portal.latest_cancellation.effective_date)} revertido em {new Date(portal.latest_cancellation.reversal.reversed_at).toLocaleString('pt-BR')} pela confirmação de teste; o evento permanece auditado.</small></p>}
              {(portal.payment_adjustments?.length ?? 0) > 0 && (
                <details>
                  <summary>Ajustes de cobrança de teste</summary>
                  <ul>
                    {portal.payment_adjustments!.map((ajuste) => (
                      <li key={`${ajuste.period_start}-${ajuste.amount_minor}-${ajuste.created_at}`}>Estorno de {(ajuste.amount_minor / 100).toLocaleString('pt-BR', { style: 'currency', currency: ajuste.currency })} no período iniciado em {dataLocal(ajuste.period_start)}; não gera crédito retroativo de uso.</li>
                    ))}
                  </ul>
                </details>
              )}
              <ul>
                {portal.periods.map((periodo) => (
                  <li key={`${periodo.period_start}-${periodo.period_end}`}>{dataLocal(periodo.period_start)}–{dataLocal(periodo.period_end)}: {rotuloPeriodoComercial(periodo, periodo.scheduled ? (periodo.period_kind === 'initial' ? 'início pago agendado' : 'renovação agendada') : rotuloAcesso(periodo.access_state), portal.subscription?.closure_effective_date)}</li>
                ))}
              </ul>
              {portal.subscription.status === 'cancelled' && portal.subscription.cancellation_reversal_available === true && (
                <div className="card-actions">
                  {confirmarReversao ? (
                    <>
                      <span>Reverter antes da data efetiva restaura a renovação no modo teste e não altera períodos já confirmados.</span>
                      <button id="portal-confirmar-reversao" type="button" disabled={ocupado} onClick={reverter}>{ocupado ? 'Revertendo…' : 'Confirmar reversão'}</button>
                      <button type="button" disabled={ocupado} onClick={() => setConfirmarReversao(false)}>Manter cancelamento</button>
                    </>
                  ) : <button type="button" disabled={ocupado} onClick={() => setConfirmarReversao(true)}>Reverter cancelamento de teste</button>}
                </div>
              )}
              {!['cancelled', 'closed'].includes(portal.subscription.status) && (
                <div className="card-actions">
                  {confirmar ? (
                    <>
                      <span>Cancelar impede novas renovações; períodos já confirmados continuam até o fim.</span>
                      <button id="portal-confirmar-cancelamento" type="button" disabled={ocupado} onClick={cancelar}>{ocupado ? 'Cancelando…' : 'Confirmar cancelamento'}</button>
                      <button type="button" disabled={ocupado} onClick={() => setConfirmar(false)}>Manter renovação</button>
                    </>
                  ) : <button type="button" disabled={ocupado} onClick={() => setConfirmar(true)}>Cancelar renovação de teste</button>}
                </div>
              )}
            </>
          ) : <div className="empty"><strong>Nenhuma assinatura neste cliente.</strong><span>Este portal está vinculado somente ao cliente de cobrança que originou a sessão.</span></div>}
          {erro && <p className="erro" role="alert">{erro}</p>}
          <p><small>Esta sessão expira em {portal.expires_at ? new Date(portal.expires_at).toLocaleString('pt-BR') : 'instante indisponível'} e não aceita espaço, cliente ou assinatura informados pelo navegador.</small></p>
        </section>
      )}
    </main>
  );
}

function App() {
  const [area, setArea] = useState<Area>('conversa');
  const [saude, setSaude] = useState<Carregamento>('verificando');
  const [sessao, setSessao] = useState<Sessao | null | 'verificando'>('verificando');
  const [contaPlano, setContaPlano] = useState<ContaPlano | null>(null);
  const [contaPlanoErro, setContaPlanoErro] = useState(false);
  const [cobrancaOcupada, setCobrancaOcupada] = useState(false);
  const [erroCobranca, setErroCobranca] = useState('');
  const [checkoutOcupado, setCheckoutOcupado] = useState('');
  const [erroCheckout, setErroCheckout] = useState('');
  const [confirmarCancelamentoAssinatura, setConfirmarCancelamentoAssinatura] = useState(false);
  const [confirmarReversaoCancelamento, setConfirmarReversaoCancelamento] = useState(false);
  const [confirmarReativacao, setConfirmarReativacao] = useState(false);
  const [consentimentoReativacaoMarcado, setConsentimentoReativacaoMarcado] = useState(false);
  const [confirmarRetiradaPrevias, setConfirmarRetiradaPrevias] = useState(false);
  const [erroRetiradaPrevias, setErroRetiradaPrevias] = useState('');
  const [confirmarMudancaPlano, setConfirmarMudancaPlano] = useState<'solo' | 'pro' | ''>('');
  const [mudancaPlanoOcupada, setMudancaPlanoOcupada] = useState('');
  const [portalCobrancaUrl, setPortalCobrancaUrl] = useState('');
  const [portalCobrancaOcupado, setPortalCobrancaOcupado] = useState(false);
  const [portalCobrancaRevogado, setPortalCobrancaRevogado] = useState(false);
  const [checkoutFocoPendente, setCheckoutFocoPendente] = useState(false);
  const checkoutStatusRef = useRef<HTMLParagraphElement>(null);
  const [conviteTrial, setConviteTrial] = useState('');
  const [conviteTrialOcupado, setConviteTrialOcupado] = useState(false);
  const [erroConviteTrial, setErroConviteTrial] = useState('');
  const [instalacoes, setInstalacoes] = useState<Instalacao[]>([]);
  const [projetos, setProjetos] = useState<Projeto[]>([]);
  const [clientes, setClientes] = useState<Cliente[]>([]);
  const [resumos, setResumos] = useState<Record<string, ResumoProjeto>>({});
  const [objetivos, setObjetivos] = useState<Objetivo[]>([]);
  const [custos, setCustos] = useState<Record<string, CustosObjetivo>>({});
  const [projecoes, setProjecoes] = useState<Record<string, ProjecaoEntrega>>({});
  const [planos, setPlanos] = useState<Record<string, Plano[]>>({});
  const [invocacoes, setInvocacoes] = useState<Record<string, InvocacaoModelo[]>>({});
  const [dependencias, setDependencias] = useState<Record<string, DependenciasObjetivo>>({});
  const [evidencias, setEvidencias] = useState<Record<string, EvidenciaManifesto[]>>({});
  const [decisoesHumanas, setDecisoesHumanas] = useState<DecisaoHumana[]>([]);
  const [preferencias, setPreferencias] = useState<PreferenciasNotificacao | undefined>();
  const [rotinas, setRotinas] = useState<RotinaAgente[]>([]);
  const [notificacoes, setNotificacoes] = useState<NotificacaoAgente[]>([]);
  const [priorizacao, setPriorizacao] = useState<PriorizacaoObjetivos | undefined>();
  const [decisaoOcupada, setDecisaoOcupada] = useState('');
  const [escolhaPlanoOcupada, setEscolhaPlanoOcupada] = useState('');
  const [erroEscolhaPlano, setErroEscolhaPlano] = useState<{ projectId: string; message: string } | null>(null);
  const [confirmarExclusaoPlano, setConfirmarExclusaoPlano] = useState('');
  const [confirmarExclusaoIntegracao, setConfirmarExclusaoIntegracao] = useState('');
  const [erroEscolhaIntegracao, setErroEscolhaIntegracao] = useState<{ installationId: string; message: string } | null>(null);
  const integracaoIdempotencyRef = useRef<Record<string, string>>({});
  const planoIdempotencyRef = useRef<Record<string, string>>({});
  const retiradaPreviasIdempotencyRef = useRef(crypto.randomUUID());
  const projecaoCursorRef = useRef<Record<string, string>>({});
  const [mensagens, setMensagens] = useState<Mensagem[]>([]);
  const ultimaMensagemSeqRef = useRef(0);
  const clienteIdempotencyRef = useRef(crypto.randomUUID());
  const clienteExternalRef = useRef(`painel-${crypto.randomUUID()}`);
  const objetivoIdempotencyRef = useRef(crypto.randomUUID());
  const envioIdempotencyRef = useRef(crypto.randomUUID());
  const [reconexao, setReconexao] = useState<'conectado' | 'reconectando' | 'erro'>('conectado');
  const [activeProjectId, setActiveProjectId] = useState(() => localStorage.getItem('fio.projeto') ?? '');
  const [texto, setTexto] = useState('');
  const [objetivoForm, setObjetivoForm] = useState({
    title: '',
    action: 'acompanhar e verificar a entrega',
    success_condition: '',
    check_name: '',
    sha: '',
    budget_amount: 0,
    priority: 100,
    request_text: '',
    expected_outcome: '',
    client_mode: 'internal',
    client_id: '',
    new_client_name: '',
    contact_name: '',
    contact_email: '',
    pr_numbers: '',
  });
  const [erroAcao, setErroAcao] = useState('');
  const [erroEnvioTeste, setErroEnvioTeste] = useState('');
  const [errosDecisao, setErrosDecisao] = useState<Record<string, string>>({});
  const autenticado = sessao !== null && sessao !== 'verificando';

  async function carregar(incremental = true) {
    try {
      const prontidao = await fetch('/health/ready');
      setSaude(prontidao.ok ? 'pronto' : 'erro');
      try {
        const sessaoAtual = await api<Sessao>('/v1/auth/session');
        setSessao(sessaoAtual);
      } catch (error) {
        if ((error as { status?: number }).status === 401) {
          setSessao(null);
          setSaude('expirado');
          return;
        }
        throw error;
      }
      try {
        setContaPlano(await api<ContaPlano>('/v1/account/plan'));
        setContaPlanoErro(false);
      } catch {
        setContaPlano(null);
        setContaPlanoErro(true);
      }
      const [inst, proj, goals, clients] = await Promise.all([
        api<Instalacao[]>('/v1/integrations/github/installations'),
        api<Projeto[]>('/v1/projects'),
        api<Objetivo[]>('/v1/goals'),
        api<Cliente[]>('/v1/clients'),
      ]);
      setInstalacoes(inst);
      setProjetos(proj);
      setObjetivos(goals);
      setClientes(clients);
      try {
        const response = await api<{ decisions: DecisaoHumana[] }>('/v1/decisions');
        setDecisoesHumanas(response.decisions);
      } catch {
        setDecisoesHumanas([]);
      }
      try {
        setPreferencias(await api<PreferenciasNotificacao>('/v1/notification-preferences'));
        const [rotinaResponse, notificacaoResponse, prioridadeResponse] = await Promise.all([
          api<{ routines: RotinaAgente[] }>('/v1/agent-routines'),
          api<{ notifications: NotificacaoAgente[] }>('/v1/agent-notifications'),
          api<PriorizacaoObjetivos>('/v1/goals/prioritized'),
        ]);
        setRotinas(rotinaResponse.routines);
        setNotificacoes(notificacaoResponse.notifications);
        setPriorizacao(prioridadeResponse);
      } catch {
        setRotinas([]);
        setNotificacoes([]);
        setPriorizacao(undefined);
      }
      const msgs = await api<Mensagem[]>(`/v1/conversation/messages?since_seq=${incremental ? ultimaMensagemSeqRef.current : 0}`);
      if (msgs.length > 0) {
        setMensagens((atuais) => {
          const porId = new Map(atuais.map((mensagem) => [mensagem.id, mensagem]));
          msgs.forEach((mensagem) => porId.set(mensagem.id, mensagem));
          return [...porId.values()].sort((a, b) => (a.seq ?? 0) - (b.seq ?? 0));
        });
        ultimaMensagemSeqRef.current = Math.max(...msgs.map((mensagem) => mensagem.seq ?? 0), ultimaMensagemSeqRef.current);
      }
      const resumoEntries = await Promise.all(
        proj.slice(0, 20).map(async (projeto) => {
          try {
            return [projeto.id, await api<ResumoProjeto>(`/v1/projects/${projeto.id}/facts/summary`)] as const;
          } catch {
            return [projeto.id, {}] as const;
          }
        }),
      );
      setResumos(Object.fromEntries(resumoEntries));
      const custoEntries = await Promise.all(
        goals.slice(0, 30).map(async (objetivo) => {
          try {
            return [objetivo.id, await api<CustosObjetivo>(`/v1/goals/${objetivo.id}/costs`)] as const;
          } catch {
            return [objetivo.id, null] as const;
          }
        }),
      );
      setCustos(Object.fromEntries(custoEntries.filter((entry): entry is readonly [string, CustosObjetivo] => entry[1] !== null)));
      const projecaoEntries = await Promise.all(
        goals.slice(0, 30).map(async (objetivo) => {
          const cursor = projecaoCursorRef.current[objetivo.id];
          const suffix = `?client_schema_version=1${cursor ? `&since_cursor=${encodeURIComponent(cursor)}` : ''}`;
          try {
            const projecao = await api<ProjecaoResposta>(`/v1/goals/${objetivo.id}/delivery-projection${suffix}`);
            if (projecao.changed) {
              projecaoCursorRef.current[objetivo.id] = projecao.cursor;
              return [objetivo.id, projecao] as const;
            }
          } catch {
            return [objetivo.id, null] as const;
          }
          return [objetivo.id, null] as const;
        }),
      );
      setProjecoes((atuais) => {
        const proximas: Record<string, ProjecaoEntrega> = {};
        goals.forEach((objetivo) => {
          const anterior = atuais[objetivo.id];
          if (anterior) proximas[objetivo.id] = anterior;
        });
        projecaoEntries.forEach(([goalId, projecao]) => {
          if (projecao) proximas[goalId] = projecao;
        });
        return proximas;
      });
      const planoEntries = await Promise.all(
        goals.slice(0, 30).map(async (objetivo) => {
          try {
            return [objetivo.id, await api<Plano[]>(`/v1/goals/${objetivo.id}/plans`)] as const;
          } catch {
            return [objetivo.id, []] as const;
          }
        }),
      );
      setPlanos(Object.fromEntries(planoEntries));
      const invocacaoEntries = await Promise.all(
        goals.slice(0, 30).map(async (objetivo) => {
          try {
            return [objetivo.id, await api<InvocacaoModelo[]>(`/v1/goals/${objetivo.id}/model-invocations`)] as const;
          } catch {
            return [objetivo.id, []] as const;
          }
        }),
      );
      setInvocacoes(Object.fromEntries(invocacaoEntries));
      const dependenciaEntries = await Promise.all(
        goals.slice(0, 30).map(async (objetivo) => {
          try {
            return [objetivo.id, await api<DependenciasObjetivo>(`/v1/goals/${objetivo.id}/dependencies`)] as const;
          } catch {
            return [objetivo.id, { dependencies: [], events: [] }] as const;
          }
        }),
      );
      setDependencias(Object.fromEntries(dependenciaEntries));
      const evidenciaEntries = await Promise.all(
        goals.slice(0, 30).map(async (objetivo) => {
          try {
            const response = await api<{ manifests: EvidenciaManifesto[] }>(`/v1/goals/${objetivo.id}/evidence-manifests`);
            return [objetivo.id, response.manifests] as const;
          } catch {
            return [objetivo.id, []] as const;
          }
        }),
      );
      setEvidencias(Object.fromEntries(evidenciaEntries));
      setReconexao((estado) => (estado === 'reconectando' ? 'conectado' : estado));
    } catch {
      setReconexao('erro');
    }
  }

  useEffect(() => {
    carregar(false);
    const intervalo = window.setInterval(() => {
      setReconexao((estado) => (estado === 'erro' ? 'reconectando' : estado));
      carregar(true);
    }, 6000);
    return () => window.clearInterval(intervalo);
  }, []);

  useEffect(() => {
    if (activeProjectId) localStorage.setItem('fio.projeto', activeProjectId);
  }, [activeProjectId]);

  useEffect(() => {
    if (!confirmarExclusaoIntegracao) return;
    document.getElementById(`confirmar-remocao-integracao-${confirmarExclusaoIntegracao}`)?.focus();
  }, [confirmarExclusaoIntegracao]);


  useEffect(() => {
    if (!confirmarCancelamentoAssinatura) return;
    document.getElementById('confirmar-cancelamento-assinatura')?.focus();
  }, [confirmarCancelamentoAssinatura]);

  useEffect(() => {
    if (!confirmarReversaoCancelamento) return;
    document.getElementById('confirmar-reversao-cancelamento')?.focus();
  }, [confirmarReversaoCancelamento]);

  useEffect(() => {
    if (!confirmarReativacao) return;
    document.getElementById('consentimento-reativacao')?.focus();
  }, [confirmarReativacao]);

  useEffect(() => {
    if (!confirmarRetiradaPrevias) return;
    document.getElementById('confirmar-retirada-previas')?.focus();
  }, [confirmarRetiradaPrevias]);

  useEffect(() => {
    if (!confirmarMudancaPlano) return;
    document.getElementById(`confirmar-mudanca-plano-${confirmarMudancaPlano}`)?.focus();
  }, [confirmarMudancaPlano]);

  useEffect(() => {
    if (!confirmarExclusaoPlano) return;
    document.getElementById(`confirmar-remocao-projeto-${confirmarExclusaoPlano}`)?.focus();
  }, [confirmarExclusaoPlano]);


  useEffect(() => {
    if (!checkoutFocoPendente || !contaPlano?.latest_checkout) return;
    if (!['created', 'returned'].includes(contaPlano.latest_checkout.status)) return;
    checkoutStatusRef.current?.scrollIntoView({ block: 'nearest' });
    checkoutStatusRef.current?.focus();
    setCheckoutFocoPendente(false);
  }, [checkoutFocoPendente, contaPlano]);

  const projetoAtivo = useMemo(
    () =>
      projetos.find((projeto) => projeto.id === activeProjectId && projeto.plan_state === 'included') ??
      projetos.find((projeto) => projeto.plan_state === 'included'),
    [activeProjectId, projetos],
  );
  const avaliacaoConvertivel = Boolean(contaPlano?.current && contaPlano.current.plan_key === 'trial' && contaPlano.current.access_state === 'trialing' && !contaPlano.billing_subscription);
  const consentimentoReativacaoAtivo = Boolean(contaPlano?.reactivation?.active_consent);
  const reativacaoComercialPermitida = contaPlano?.reactivation?.required !== true || consentimentoReativacaoAtivo;
  const reversaoCancelamentoPossivel = contaPlano?.billing_subscription?.cancellation_reversal_available === true;
  const mudancaPlanoAgendada = contaPlano?.latest_plan_change?.status === 'scheduled' ? contaPlano.latest_plan_change : null;
  const dataEfetivaMudanca = contaPlano?.history[0]?.period_end ?? contaPlano?.current?.period_end ?? '';
  const planoMudancaAlvoKey = contaPlano?.billing_subscription?.plan_key === 'solo' ? 'pro' : contaPlano?.billing_subscription?.plan_key === 'pro' ? 'solo' : null;
  const planoMudancaAlvo = planoMudancaAlvoKey
    ? contaPlano?.catalog.find((plano) => plano.plan_key === planoMudancaAlvoKey && plano.lifecycle_status === 'active') ?? null
    : null;
  const objetivosEmDecisao = objetivos.filter((objetivo) => ['waiting_decision', 'paused', 'verifying'].includes(objetivo.state) && !decisoesHumanas.some((decisao) => decisao.goal_id === objetivo.id && ['pending', 'deferred'].includes(decisao.status)));
  const criterioVisivel = objetivoForm.success_condition.trim() && objetivoForm.title.trim() && objetivoForm.request_text.trim() && objetivoForm.expected_outcome.trim() && projetoAtivo;

  async function associarCobrancaTeste() {
    setErroCobranca('');
    setCobrancaOcupada(true);
    try {
      await api('/v1/account/billing-customer', mutacao('POST', {}));
      setContaPlano(await api<ContaPlano>('/v1/account/plan'));
      setContaPlanoErro(false);
    } catch {
      setErroCobranca('Não foi possível associar a cobrança de teste; apenas o dono do espaço pode executar esta ação.');
    } finally {
      setCobrancaOcupada(false);
    }
  }

  async function atualizarContaPlano() {
    setContaPlano(await api<ContaPlano>('/v1/account/plan'));
    setContaPlanoErro(false);
  }

  async function criarCheckoutTeste(planKey: 'solo' | 'pro') {
    setErroCheckout('');
    setCheckoutOcupado(planKey);
    try {
      await api('/v1/account/checkout-sessions', mutacao('POST', {
        idempotency_key: `checkout-${planKey}-${crypto.randomUUID()}`,
        plan_key: planKey,
      }));
      await atualizarContaPlano();
      setCheckoutFocoPendente(true);
    } catch {
      setErroCheckout('Não foi possível criar o checkout de teste; verifique cliente de cobrança, plano ou processamento existente.');
    } finally {
      setCheckoutOcupado('');
    }
  }

  async function registrarRetornoCheckout(checkoutId: string) {
    setErroCheckout('');
    setCheckoutOcupado('retorno');
    try {
      await api(`/v1/account/checkout-sessions/${checkoutId}/return`, mutacao('POST', {}));
      await atualizarContaPlano();
      setCheckoutFocoPendente(true);
    } catch {
      setErroCheckout('Não foi possível registrar o retorno do checkout de teste; o estado anterior foi preservado.');
    } finally {
      setCheckoutOcupado('');
    }
  }

  async function prepararPortalCobranca() {
    setErroCheckout('');
    setPortalCobrancaRevogado(false);
    setPortalCobrancaOcupado(true);
    try {
      const resposta = await api<{ portal_path: string }>('/v1/account/billing-portal-session', mutacao('POST', {}));
      setPortalCobrancaUrl(resposta.portal_path);
    } catch {
      setErroCheckout('Não foi possível preparar o portal de cobrança de teste.');
    } finally {
      setPortalCobrancaOcupado(false);
    }
  }

  async function revogarPortaisCobranca() {
    setErroCheckout('');
    setPortalCobrancaOcupado(true);
    try {
      await api('/v1/account/billing-portal-sessions/revoke-open', mutacao('POST', {}));
      setPortalCobrancaUrl('');
      setPortalCobrancaRevogado(true);
    } catch {
      setErroCheckout('Não foi possível revogar os portais de cobrança de teste.');
    } finally {
      setPortalCobrancaOcupado(false);
    }
  }

  async function cancelarAssinaturaTeste() {
    setErroCheckout('');
    setCheckoutOcupado('cancelamento');
    try {
      await api('/v1/account/billing-subscription/cancel', mutacao('POST', {}));
      await atualizarContaPlano();
      setConfirmarCancelamentoAssinatura(false);
    } catch {
      setErroCheckout('Não foi possível cancelar a renovação de teste; a assinatura anterior foi preservada.');
    } finally {
      setCheckoutOcupado('');
    }
  }

  async function reverterCancelamentoTeste() {
    setErroCheckout('');
    setCheckoutOcupado('reversao-cancelamento');
    try {
      await api('/v1/account/billing-subscription/reverse-cancellation', mutacao('POST', {}));
      await atualizarContaPlano();
      setConfirmarReversaoCancelamento(false);
    } catch {
      setErroCheckout('Não foi possível reverter o cancelamento de teste; o estado anterior foi preservado.');
    } finally {
      setCheckoutOcupado('');
    }
  }

  async function revalidarConsentimentoReativacao() {
    setErroCheckout('');
    setCheckoutOcupado('consentimento-reativacao');
    try {
      await api('/v1/account/billing-reactivation-consent', mutacao('POST', { confirmed: true }));
      await atualizarContaPlano();
      setConfirmarReativacao(false);
      setConsentimentoReativacaoMarcado(false);
    } catch {
      setErroCheckout('Não foi possível registrar o consentimento de reativação; nenhum checkout foi criado.');
    } finally {
      setCheckoutOcupado('');
    }
  }

  async function retirarAcessoPrevias() {
    setErroRetiradaPrevias('');
    setCheckoutOcupado('retirada-previas');
    try {
      await api('/v1/account/preview-access/withdraw', mutacao('POST', {
        idempotency_key: `retirada-previas-${retiradaPreviasIdempotencyRef.current}`,
        confirmed: true,
      }));
      await atualizarContaPlano();
      setConfirmarRetiradaPrevias(false);
      retiradaPreviasIdempotencyRef.current = crypto.randomUUID();
    } catch {
      setErroRetiradaPrevias('Não foi possível retirar o acesso às prévias; as sessões anteriores foram preservadas.');
    } finally {
      setCheckoutOcupado('');
    }
  }

  async function agendarMudancaPlano(planKey: 'solo' | 'pro') {
    setErroCheckout('');
    setMudancaPlanoOcupada(planKey);
    try {
      await api('/v1/account/billing-subscription/plan-change', mutacao('POST', {
        idempotency_key: `mudanca-plano-${planKey}-${crypto.randomUUID()}`,
        plan_key: planKey,
      }));
      await atualizarContaPlano();
      setConfirmarMudancaPlano('');
    } catch (error) {
      let codigo = '';
      try {
        codigo = JSON.parse((error as Error).message)?.error ?? '';
      } catch {
        // resposta não JSON mantém a causa genérica
      }
      const mensagens: Record<string, string> = {
        plan_change_requires_selection: 'O downgrade exige escolher explicitamente quais projetos/integrações ficam dentro da franquia antes de agendar.',
        plan_change_already_scheduled: 'Já existe uma mudança agendada; cancele-a antes de criar outra.',
        plan_change_requires_active_subscription: 'A mudança só pode ser agendada com assinatura ativa; regularize o pagamento primeiro.',
        checkout_price_unavailable: 'O preço de teste do plano de destino está indisponível; nenhuma mudança foi agendada.',
      };
      setErroCheckout(mensagens[codigo] ?? 'Não foi possível agendar a mudança; verifique assinatura ativa, mudança existente ou seleção exigida pelo downgrade.');
    } finally {
      setMudancaPlanoOcupada('');
    }
  }

  async function cancelarMudancaPlano() {
    setErroCheckout('');
    setMudancaPlanoOcupada('cancelar');
    try {
      await api('/v1/account/billing-subscription/plan-change/cancel', mutacao('POST', {}));
      await atualizarContaPlano();
    } catch {
      setErroCheckout('Não foi possível cancelar a mudança agendada; o estado anterior foi preservado.');
    } finally {
      setMudancaPlanoOcupada('');
    }
  }

  async function ativarConviteTrial(event: React.FormEvent) {
    event.preventDefault();
    setErroConviteTrial('');
    setConviteTrialOcupado(true);
    try {
      await api('/v1/account/trial-invitations/accept', mutacao('POST', { token: conviteTrial.trim() }));
      setConviteTrial('');
      await carregar(true);
    } catch (error) {
      let codigo = '';
      try {
        codigo = JSON.parse((error as Error).message)?.error ?? '';
      } catch {
        // resposta não JSON mantém a causa genérica
      }
      const mensagens: Record<string, string> = {
        invite_expired: 'Convite expirado; solicite uma nova emissão controlada.',
        invite_already_used: 'Convite já consumido por outro espaço.',
        invite_catalog_retired: 'A versão do convite não está mais ativa; solicite nova emissão.',
        plan_activation_unavailable: 'Este espaço já possui período comercial ou de avaliação.',
        invalid_invite_token: 'Código malformado; confira os 64 caracteres do convite.',
      };
      setErroConviteTrial(mensagens[codigo] ?? 'Convite inválido, inexistente ou indisponível.');
    } finally {
      setConviteTrialOcupado(false);
    }
  }

  async function sair() {
    await fetch('/v1/auth/logout', { method: 'POST', headers: { 'x-fio-csrf': cookie('fio_csrf') ?? '' } });
    setSessao(null);
  }

  async function enviarMensagem(event: React.FormEvent) {
    event.preventDefault();
    const corpo = texto.trim();
    if (!corpo) return;
    setErroAcao('');
    try {
      const criada = await api<Mensagem>('/v1/conversation/messages', mutacao('POST', {
        idempotency_key: crypto.randomUUID(),
        body: corpo,
      }));
      setMensagens((atuais) => {
        if (atuais.some((mensagem) => mensagem.id === criada.id)) return atuais;
        return [...atuais, criada].sort((a, b) => (a.seq ?? 0) - (b.seq ?? 0));
      });
      ultimaMensagemSeqRef.current = Math.max(ultimaMensagemSeqRef.current, criada.seq ?? 0);
      setTexto('');
    } catch {
      setErroAcao('Não foi possível guardar a mensagem. Ela não foi enviada como ação.');
    }
  }

  async function criarObjetivo(event: React.FormEvent) {
    event.preventDefault();
    if (!projetoAtivo || !criterioVisivel) return;
    setErroAcao('');
    const wait = objetivoForm.check_name && objetivoForm.sha
      ? {
          type: 'event',
          event: 'github.check_run',
          check_name: objetivoForm.check_name,
          sha: objetivoForm.sha,
          criterion_key: 'c1',
        }
      : undefined;
    try {
      let clientesVinculados: Array<{ client_id: string; recipient_id?: string; role: 'primary' }> = [];
      let clienteCriadoId: string | null = null;
      if (objetivoForm.client_mode === 'existing' && objetivoForm.client_id) {
        const cliente = clientes.find((item) => item.id === objetivoForm.client_id);
        if (!cliente) throw new Error('cliente ausente');
        clientesVinculados = [{
          client_id: cliente.id,
          ...(cliente.contacts[0] ? { recipient_id: cliente.contacts[0].id } : {}),
          role: 'primary',
        }];
      }
      if (objetivoForm.client_mode === 'new') {
        if (!objetivoForm.new_client_name.trim()) throw new Error('cliente sem nome');
        const temContato = objetivoForm.contact_name.trim() || objetivoForm.contact_email.trim();
        const criado = await api<{ id: string; contact?: ContatoCliente | null }>('/v1/clients', mutacao('POST', {
          idempotency_key: clienteIdempotencyRef.current,
          external_ref: clienteExternalRef.current,
          display_name: objetivoForm.new_client_name.trim(),
          ...(temContato ? {
            contact_name: objetivoForm.contact_name.trim(),
            contact_email: objetivoForm.contact_email.trim(),
          } : {}),
        }));
        clienteCriadoId = criado.id;
        clientesVinculados = [{
          client_id: criado.id,
          ...(criado.contact ? { recipient_id: criado.contact.id } : {}),
          role: 'primary',
        }];
      }
      const prs = objetivoForm.pr_numbers
        .split(/[,\s]+/)
        .map((numero) => numero.trim())
        .filter(Boolean);
      if (prs.some((numero) => !/^[0-9]+$/.test(numero))) throw new Error('PR inválido');
      const criterion_links = [...new Set(prs)].map((numero) => ({
        criterion_key: 'c1',
        project_id: projetoAtivo.id,
        fact_key: `pull_request:${numero}`,
        role: 'coverage',
      }));
      await api('/v1/goals', mutacao('POST', {
        idempotency_key: objetivoIdempotencyRef.current,
        title: objetivoForm.title,
        action: objetivoForm.action,
        success_condition: objetivoForm.success_condition,
        project_id: projetoAtivo.id,
        priority: Number(objetivoForm.priority),
        budget_amount: Number(objetivoForm.budget_amount),
        budget_currency: 'USD',
        request_text: objetivoForm.request_text,
        expected_outcome: objetivoForm.expected_outcome,
        request_origin: 'manual_paste',
        clients: clientesVinculados,
        sources: [
          {
            key: 'pedido-colado',
            kind: 'conversation',
            version: 'revisão atual do formulário',
            origin: 'manual_paste',
            digest: null,
            metadata: {},
          },
          ...(projetoAtivo.head_sha ? [{
            key: 'head-do-projeto',
            kind: 'other',
            version: projetoAtivo.head_sha,
            origin: `${projetoAtivo.provider}:${projetoAtivo.name}`,
            digest: null,
            metadata: {},
          }] : []),
        ],
        wait_condition: wait,
        criteria: [{
          key: 'c1',
          description: objetivoForm.success_condition,
          required: true,
          expected_proof: wait ? { kind: 'check', check_name: objetivoForm.check_name, sha: objetivoForm.sha } : { kind: 'manual' },
          review_policy: 'required',
          source_versions: { interface: 'f48' },
        }],
        criterion_links,
      }));
      clienteIdempotencyRef.current = crypto.randomUUID();
      clienteExternalRef.current = `painel-${crypto.randomUUID()}`;
      objetivoIdempotencyRef.current = crypto.randomUUID();
      setObjetivoForm((form) => ({
        ...form,
        title: '',
        success_condition: '',
        check_name: '',
        sha: '',
        request_text: '',
        expected_outcome: '',
        pr_numbers: '',
        client_mode: clienteCriadoId ? 'existing' : form.client_mode,
        client_id: clienteCriadoId ?? form.client_id,
        new_client_name: '',
        contact_name: '',
        contact_email: '',
      }));
      await carregar(true);
    } catch (error) {
      const detalhe = error instanceof Error && error.message && !/^[0-9]+$/.test(error.message) ? ` ${error.message}` : '';
      setErroAcao(`Objetivo não criado. Revise cliente, vínculos e critério antes de tentar de novo.${detalhe}`);
    }
  }

  async function transicao(objetivo: Objetivo, tipo: 'resume' | 'cancel' | 'pause') {
    setErroAcao('');
    try {
      await api(`/v1/goals/${objetivo.id}/${tipo}`, mutacao('POST', {
        idempotency_key: crypto.randomUUID(),
        expected_version: objetivo.version,
        reason: tipo === 'resume' ? 'retomado na fila de decisões' : tipo === 'pause' ? 'pausado a partir do projeto' : 'cancelado na fila de decisões',
      }));
      await carregar(true);
    } catch {
      setErroAcao('A decisão não foi aplicada; a versão pode ter mudado em outra aba.');
    }
  }

  async function escolherPlanoIntegracao(instalacao: Instalacao, include: boolean) {
    setErroAcao('');
    setErroEscolhaIntegracao(null);
    const operacao = include ? 'include' : 'exclude';
    const chaveLocal = `${instalacao.id}:${operacao}`;
    if (!integracaoIdempotencyRef.current[chaveLocal]) integracaoIdempotencyRef.current[chaveLocal] = crypto.randomUUID();
    setEscolhaPlanoOcupada(chaveLocal);
    try {
      await api(`/v1/integrations/github/installations/${instalacao.id}/plan`, mutacao('POST', {
        idempotency_key: integracaoIdempotencyRef.current[chaveLocal],
        include,
        reason: 'escolha manual na área Projetos',
      }));
      delete integracaoIdempotencyRef.current[chaveLocal];
      setConfirmarExclusaoIntegracao('');
      await carregar(true);
    } catch (error) {
      let codigo = '';
      try { codigo = JSON.parse((error as Error).message)?.error ?? ''; } catch { /* resposta não JSON */ }
      setErroEscolhaIntegracao({
        installationId: instalacao.id,
        message: codigo === 'integration_plan_capacity'
          ? 'A franquia de integrações está cheia; remova explicitamente outra integração antes de incluir esta.'
          : 'A escolha da integração não foi aplicada; confira estado, permissão e idempotência.',
      });
    } finally {
      setEscolhaPlanoOcupada('');
    }
  }

  async function escolherPlanoProjeto(projeto: Projeto, include: boolean) {
    setErroAcao('');
    setErroEscolhaPlano(null);
    const operacao = include ? 'include' : 'exclude';
    const chaveLocal = `${projeto.id}:${operacao}`;
    if (!planoIdempotencyRef.current[chaveLocal]) {
      planoIdempotencyRef.current[chaveLocal] = crypto.randomUUID();
    }
    setEscolhaPlanoOcupada(chaveLocal);
    try {
      await api(`/v1/projects/${projeto.id}/plan-selection`, mutacao('POST', {
        idempotency_key: planoIdempotencyRef.current[chaveLocal],
        include,
        reason: 'escolha manual na área Projetos',
      }));
      delete planoIdempotencyRef.current[chaveLocal];
      setConfirmarExclusaoPlano('');
      setErroEscolhaPlano(null);
      await carregar(true);
    } catch (error) {
      let codigo = '';
      try {
        codigo = JSON.parse((error as Error).message)?.error ?? '';
      } catch {
        // resposta não JSON mantém a causa genérica
      }
      setErroEscolhaPlano({
        projectId: projeto.id,
        message: codigo === 'integration_plan_limited'
          ? 'A integração deste projeto está fora da franquia; inclua a integração antes do projeto.'
          : codigo === 'project_plan_capacity'
          ? 'A franquia de projetos está cheia; remova explicitamente outro projeto antes de incluir este.'
          : 'A escolha de franquia não foi aplicada; o projeto pode estar arquivado ou a chave pode ter sido usada em outra operação.',
      });
    } finally {
      setEscolhaPlanoOcupada('');
    }
  }

  async function responderDecisao(decisao: DecisaoHumana, action: 'approve' | 'refuse' | 'defer', alternativeKey: string, motivo: string) {
    setErroAcao('');
    setErrosDecisao((atual) => ({ ...atual, [decisao.id]: '' }));
    setDecisaoOcupada(decisao.id);
    try {
      await api(`/v1/decisions/${decisao.id}/resolve`, mutacao('POST', {
        expected_version: decisao.version,
        action,
        alternative_key: alternativeKey,
        reason: motivo,
        ...(action === 'defer' ? { defer_minutes: 60 } : {}),
      }));
      await carregar(true);
    } catch (error) {
      let codigo = '';
      try {
        codigo = JSON.parse((error as Error).message)?.error ?? '';
      } catch {
        // resposta não JSON mantém a causa genérica
      }
      const mensagem = codigo === 'plan_message_quota_exceeded'
        ? 'A franquia de mensagens do período está esgotada; nenhuma nova intenção foi enfileirada.'
        : codigo === 'plan_tool_not_included'
        ? 'O plano contratado não inclui envio de mensagens neste ambiente.'
        : 'A decisão não foi aplicada; validade, versão, orçamento, permissão ou HEAD podem ter mudado em outra aba.';
      setErrosDecisao((atual) => ({ ...atual, [decisao.id]: mensagem }));
    } finally {
      setDecisaoOcupada('');
    }
  }

  async function salvarRegraDecisao(decisao: DecisaoHumana, regra: { project_id: string; approved_excerpt: string; rule_text: string; valid_hours: number }) {
    setErroAcao('');
    setDecisaoOcupada(decisao.id);
    try {
      await api(`/v1/decisions/${decisao.id}/rules`, mutacao('POST', {
        expected_version: decisao.version,
        ...regra,
      }));
      await carregar(true);
    } catch {
      setErroAcao('A regra não foi salva; ela precisa ficar limitada ao projeto afetado e à versão atual da decisão.');
    } finally {
      setDecisaoOcupada('');
    }
  }

  async function criarDecisaoEnvio(entrada: { goal_id: string; project_id: string; client_id: string; recipient_id: string; purpose: string; exact_text: string; media: Array<{ kind: string; label: string; digest: string; source_key: string }> }) {
    setErroAcao('');
    setErroEnvioTeste('');
    setDecisaoOcupada('novo-envio');
    try {
      await api(`/v1/goals/${entrada.goal_id}/send-decisions`, mutacao('POST', {
        idempotency_key: envioIdempotencyRef.current,
        project_id: entrada.project_id,
        client_id: entrada.client_id,
        recipient_id: entrada.recipient_id,
        purpose: entrada.purpose,
        exact_text: entrada.exact_text,
        media: entrada.media,
      }));
      envioIdempotencyRef.current = crypto.randomUUID();
      await carregar(true);
    } catch (error) {
      let codigo = '';
      try {
        codigo = JSON.parse((error as Error).message)?.error ?? '';
      } catch {
        // resposta não JSON mantém a causa genérica
      }
      setErroEnvioTeste(codigo === 'plan_tool_not_included'
        ? 'O plano contratado não inclui envio de mensagens neste ambiente.'
        : codigo === 'plan_not_entitled'
        ? 'Não há período de assinatura vigente para preparar envio.'
        : 'A decisão de envio não foi criada; destinatário, vínculo, saldo ou ferramenta podem estar indisponíveis.');
    } finally {
      setDecisaoOcupada('');
    }
  }

  async function criarDependenciaObjetivo(dependentGoalId: string, entrada: NovaDependenciaObjetivo) {
    setErroAcao('');
    setDecisaoOcupada(`dependencia-${dependentGoalId}`);
    try {
      const predecessor = objetivos.find((item) => item.id === entrada.predecessor_goal_id);
      await api(`/v1/goals/${dependentGoalId}/dependencies`, mutacao('POST', {
        predecessor_goal_id: entrada.predecessor_goal_id,
        criterion_key: entrada.criterion_key,
        release_mode: entrada.release_mode,
        fact_scope: {
          signal_types: ['github.check_run'],
          ...(predecessor?.project_id ? { project_ids: [predecessor.project_id] } : {}),
        },
      }));
      await carregar(true);
      return true;
    } catch (error) {
      let codigo = '';
      try {
        codigo = JSON.parse((error as Error).message)?.error ?? '';
      } catch {
        // resposta não JSON mantém o código vazio e usa a causa genérica
      }
      const causas: Record<string, string> = {
        dependency_cycle: 'o vínculo criaria um ciclo entre objetivos',
        dependency_wait_mismatch: 'a espera atual aponta para outro evento, predecessor ou critério',
        criterion_not_in_predecessor_revision: 'o critério não existe na revisão escolhida do predecessor',
        invalid_expected_revision: 'a revisão esperada não existe no predecessor atual',
        invalid_fact_scope: 'o escopo de fatos é inválido',
        dependency_conflict: 'já existe vínculo diferente para a mesma chave',
        goal_terminal: 'objetivo terminal não pode receber novo vínculo',
        goal_not_found: 'objetivo predecessor ou dependente não existe neste espaço',
      };
      const causa = causas[codigo] ?? 'ciclo, espera divergente, critério/revisão inexistente ou escopo inválido impediu a escolha';
      setErroAcao(`Dependência não registrada: ${causa}.`);
      return false;
    } finally {
      setDecisaoOcupada('');
    }
  }

  function erroRotina(error: unknown, fallback: string) {
    let codigo = '';
    try {
      codigo = JSON.parse((error as Error).message)?.error ?? '';
    } catch {
      // mantém causa genérica quando a resposta não é JSON
    }
    const causas: Record<string, string> = {
      invalid_timezone: 'fuso IANA inválido',
      invalid_local_time: 'horário local precisa estar em HH:MM',
      invalid_quiet_period: 'o silêncio exige início e fim distintos ou ambos vazios',
      invalid_simultaneous_limit: 'limite simultâneo precisa ficar entre 1 e 20',
      invalid_routine_key: 'chave de rotina precisa ser curta e segura',
      invalid_routine_kind: 'tipo de rotina ainda não suportado nesta fatia',
      routine_conflict: 'a chave já foi usada com outra configuração',
      routine_revision_conflict: 'a rotina mudou em outra aba; recarregue antes de alterar',
      invalid_silence: 'o silêncio precisa terminar no futuro',
    };
    setErroAcao(`${fallback}: ${causas[codigo] ?? 'o servidor recusou a alteração'}.`);
  }

  async function salvarPreferenciasNotificacao(entrada: PreferenciasNotificacao) {
    setErroAcao('');
    setDecisaoOcupada('rotinas-preferencias');
    try {
      const salva = await api<PreferenciasNotificacao>('/v1/notification-preferences', mutacao('PUT', entrada));
      setPreferencias(salva);
      await carregar(true);
      return true;
    } catch (error) {
      erroRotina(error, 'Preferências não salvas');
      return false;
    } finally {
      setDecisaoOcupada('');
    }
  }

  async function criarRotinaAgente(entrada: { routine_key: string; kind: string; schedule_kind: string; event_key?: string; local_time?: string; timezone: string }) {
    setErroAcao('');
    setDecisaoOcupada('rotina-criar');
    try {
      await api<RotinaAgente>('/v1/agent-routines', mutacao('POST', entrada));
      await carregar(true);
      return true;
    } catch (error) {
      erroRotina(error, 'Rotina não registrada');
      return false;
    } finally {
      setDecisaoOcupada('');
    }
  }

  async function acaoRotinaAgente(rotina: RotinaAgente, acao: 'pause' | 'resume' | 'silence') {
    setErroAcao('');
    setDecisaoOcupada(`rotina-${rotina.id}`);
    try {
      const payload: Record<string, unknown> = {
        expected_version: rotina.version,
        action: acao,
      };
      if (acao === 'silence') payload.silent_until = new Date(Date.now() + 60 * 60 * 1000).toISOString();
      if (acao === 'resume') {
        payload.timezone = rotina.timezone;
        payload.local_time = rotina.local_time;
        payload.event_key = rotina.event_key;
      }
      await api<RotinaAgente>(`/v1/agent-routines/${rotina.id}`, mutacao('PATCH', payload));
      await carregar(true);
      return true;
    } catch (error) {
      erroRotina(error, 'Rotina não alterada');
      return false;
    } finally {
      setDecisaoOcupada('');
    }
  }

  function formatarData(data: string) {
    return new Intl.DateTimeFormat('pt-BR', { timeZone: 'UTC', dateStyle: 'short' }).format(new Date(`${data}T00:00:00Z`));
  }

  function diasPeriodo(periodo: PeriodoPlano) {
    const inicio = Date.parse(`${periodo.period_start}T00:00:00Z`);
    const fim = Date.parse(`${periodo.period_end}T00:00:00Z`);
    return Math.max(0, Math.round((fim - inicio) / 86_400_000));
  }

  function nomePeriodo(periodo: PeriodoPlano) {
    return contaPlano?.catalog.find((plano) => plano.plan_key === periodo.plan_key && plano.version === periodo.catalog_version)?.display_name ?? periodo.plan_key;
  }

  function rotuloPeriodicidade(periodicity: string) {
    return periodicity === 'monthly' ? 'mensal' : periodicity === 'once' ? 'única' : periodicity;
  }

  function rotuloEstadoPlano(state: string) {
    const nomes: Record<string, string> = {
      trialing: 'avaliação',
      active: 'ativa',
      read_only: 'somente leitura',
      suspended: 'suspensa',
      cancelled: 'cancelada',
      expired: 'vencida',
    };
    return nomes[state] ?? state;
  }

  function resumoLimitesCatalogo(plano: CatalogoPlano) {
    return `${plano.limits.active_projects} projeto(s), ${plano.limits.concurrent_operations} operação(ões) simultânea(s), ${plano.limits.included_units} unidades, ${plano.limits.execution_minutes} minutos, retenção de ${plano.limits.media_retention_days} dia(s)`;
  }


  function resumoConversaoCatalogo(plano: CatalogoPlano) {
    const taxa = plano.conversion?.credits_per_execution_minute;
    if (!taxa || plano.conversion?.rounding !== 'per_operation_ceiling') return 'conversão de execução indisponível; ações onerosas ficam bloqueadas';
    return `${taxa} crédito(s) por minuto iniciado de microVM, arredondado uma vez por operação; minutos são a mesma franquia, não um segundo saldo`;
  }

  function resumoEstimativaUsoCatalogo(plano: CatalogoPlano) {
    const estimativa = plano.usage_estimate;
    if (!estimativa || estimativa.estimation_kind !== 'included_usage_estimate_not_metered_overage') {
      return 'estimativa de uso indisponível; ações onerosas ficam bloqueadas até haver tarifa válida';
    }
    const exemplo = estimativa.example;
    const exemploTexto = exemplo && typeof exemplo.credits === 'number'
      ? `${exemplo.continuous_seconds}s contam ${exemplo.billable_minutes} min e ${exemplo.credits} crédito(s)`
      : 'exemplo de consumo indisponível';
    if (!['positive_test_price', 'free_zero_test_price', 'unavailable_fail_closed'].includes(estimativa.price_disclosure || '')) {
      return 'divulgação de preço de teste indisponível; ações onerosas ficam bloqueadas';
    }
    const precoIndisponivel = estimativa.price_disclosure === 'unavailable_fail_closed';
    const media = estimativa.included_minute_average_price;
    const mediaTexto = media
      ? `média contábil estimada de ${Number(media.amount_decimal).toLocaleString('pt-BR', { style: 'currency', currency: media.currency, minimumFractionDigits: 4 })} por minuto incluído, não tarifa de excedente`
      : precoIndisponivel
        ? 'preço de teste indisponível; ações onerosas ficam bloqueadas'
        : estimativa.price_disclosure === 'free_zero_test_price'
          ? 'sem média monetária porque não há cobrança nesta hipótese'
          : 'média contábil indisponível; ações onerosas ficam bloqueadas';
    const precoExemplo = estimativa.example_usage_price_estimate;
    const precoExemploTexto = precoExemplo
      ? `uso de exemplo estimado em ${Number(precoExemplo.amount_decimal).toLocaleString('pt-BR', { style: 'currency', currency: precoExemplo.currency, minimumFractionDigits: 4 })} dentro da franquia`
      : precoIndisponivel
        ? 'uso de exemplo sem estimativa porque o preço de teste está indisponível'
        : estimativa.price_disclosure === 'free_zero_test_price'
          ? 'uso de exemplo sem preço monetário porque não há cobrança nesta hipótese'
          : 'uso de exemplo sem estimativa válida; ações onerosas ficam bloqueadas';
    const excedente = estimativa.additional_usage === 'blocked_not_billed_in_test_pilot'
      ? 'excedente é bloqueado, não cobrado neste piloto'
      : 'regra de excedente indisponível';
    return `${exemploTexto}; ${precoExemploTexto}; ${mediaTexto}; ${excedente}`;
  }

  function papeisComerciaisValidos() {
    const papeis = contaPlano?.commercial_roles;
    const pagador = papeis?.workspace_subscription_payer;
    const destinatario = papeis?.delivery_preview_recipient;
    const propriedadePagadorValida = contaPlano?.billing_customer
      ? pagador?.billing_customer_created_by_workspace_owner === true
      : pagador?.billing_customer_created_by_workspace_owner === null;
    return papeis?.schema === 'fio-commercial-roles-v1'
      && pagador?.role === 'workspace_owner_subscription_payer'
      && pagador.pays_for === 'workspace_subscription'
      && pagador.distinct_from_delivery_preview_recipient === true
      && propriedadePagadorValida
      && destinatario?.role === 'external_client_delivery_recipient'
      && destinatario.workspace_member === false
      && destinatario.subscription_required === false
      && destinatario.credential === 'independent_preview_session'
      && destinatario.workspace_auth_session_shared === false;
  }

  function resumoPapeisComerciais() {
    if (!papeisComerciaisValidos()) {
      return 'separação entre assinante e destinatário indisponível; checkout comercial bloqueado';
    }
    return 'quem paga a assinatura é o dono do espaço; destinatários de prévia são contatos externos do cliente e, quando uma prévia for autorizada, não viram membros nem precisam de assinatura para avaliar';
  }

  function resumoCustosExternosCatalogo(plano: CatalogoPlano) {
    const externos = plano.usage_estimate?.external_costs;
    if (externos?.policy !== 'visible_never_double_debited' || externos.double_debit !== 'forbidden' || externos.coverage !== 'test_provider_zero_only_real_tool_costs_pending') {
      return 'política de custos externos indisponível; integrações onerosas ficam bloqueadas';
    }
    if ((externos.test_provider_amount_minor ?? 0) === 0) {
      return 'custo externo do provedor de teste é zero; custos de ferramentas reais ainda não estão modelados nesta hipótese e, quando forem, aparecerão com pagador/origem e nunca serão debitados de novo';
    }
    return 'custos externos exigem pagador/origem visíveis e nunca são debitados de novo';
  }

  return (
    <main className="shell">
      <header className="topbar">
        <div>
          <p className="eyebrow">Fio · primeiro objetivo</p>
          <h1>Entregas verificáveis, uma conversa por espaço.</h1>
        </div>
        <details className="conta-menu">
          <summary>Conta</summary>
          {sessao === 'verificando' ? <p>Verificando sessão…</p> : autenticado ? (
            <>
              <p>{sessao.display_name}<br /><small>{sessao.workspace_name}</small></p>
              <section className="conta-plano" aria-label="Assinatura em modo teste">
                <h2>Assinatura em modo teste</h2>
                {contaPlanoErro && <p className="aviso">Assinatura indisponível no momento; os dados não foram inventados.</p>}
                {contaPlano?.current ? (
                  <>
                    <p><strong>{nomePeriodo(contaPlano.current)} v{contaPlano.current.catalog_version}</strong> · {rotuloEstadoPlano(contaPlano.current.access_state)} · {diasPeriodo(contaPlano.current)} dias · até {formatarData(contaPlano.current.period_end)}</p>
                    <dl>
                      <div><dt>Uso do período</dt><dd>{contaPlano.current.usage.used} usado · {contaPlano.current.usage.reserved} reservado · {contaPlano.current.usage.available} disponível de {contaPlano.current.limit_amount} unidades ({contaPlano.current.currency})</dd></div>
                      <div><dt>Contrato</dt><dd>cópia imutável {contaPlano.current.contract_digest.slice(0, 12)}…</dd></div>
                    </dl>
                  </>
                ) : !contaPlanoErro && (
                  <>
                    <p>Nenhum período vigente. Leitura, histórico e exportação permanecem disponíveis quando houver contrato anterior.</p>
                    {contaPlano && contaPlano.history.length === 0 && <form className="convite-trial" onSubmit={ativarConviteTrial}>
                      <label>
                        Código do convite de avaliação
                        <input
                          type="password"
                          value={conviteTrial}
                          onChange={(event) => setConviteTrial(event.target.value)}
                          autoComplete="off"
                          minLength={64}
                          maxLength={64}
                          required
                        />
                      </label>
                      <button type="submit" disabled={conviteTrialOcupado || conviteTrial.trim().length !== 64}>
                        {conviteTrialOcupado ? 'Ativando…' : 'Ativar avaliação'}
                      </button>
                      {erroConviteTrial && <p className="erro" role="alert">{erroConviteTrial}</p>}
                      <p><small>O convite é de uso único, encerra em 7 dias e não renova automaticamente.</small></p>
                    </form>}
                  </>
                )}
                {contaPlano && (
                  <>
                    <p>Histórico: {contaPlano.history.length} período(s) preservado(s); exportação incluída: {contaPlano.support.export_included ? 'sim' : 'não'}.</p>
                    <p><small>Papéis comerciais: {resumoPapeisComerciais()}.</small></p>
                    {contaPlano.billing_customer ? (
                      <p>Cobrança de teste associada: {contaPlano.billing_customer.provider} · cliente {contaPlano.billing_customer.provider_customer_id.slice(0, 14)}… · sem cartão armazenado.</p>
                    ) : (
                      <div className="card-actions">
                        <button type="button" disabled={cobrancaOcupada || !papeisComerciaisValidos()} onClick={associarCobrancaTeste}>{cobrancaOcupada ? 'Associando…' : 'Associar cobrança de teste'}</button>
                        {erroCobranca && <p className="erro" role="alert">{erroCobranca}</p>}
                      </div>
                    )}
                    {contaPlano.billing_customer && (
                      <div className="card-actions">
                        <button type="button" disabled={portalCobrancaOcupado || !papeisComerciaisValidos()} onClick={prepararPortalCobranca}>{portalCobrancaOcupado ? 'Preparando…' : 'Preparar portal de cobrança de teste'}</button>
                        {portalCobrancaUrl && <a href={portalCobrancaUrl} target="_blank" rel="noopener noreferrer">Abrir portal de cobrança de teste</a>}
                        <button type="button" disabled={portalCobrancaOcupado} onClick={revogarPortaisCobranca}>Revogar portais abertos</button>
                        {portalCobrancaRevogado && <span role="status">Portais abertos revogados.</span>}
                      </div>
                    )}
                    {contaPlano.billing_subscription && (
                      <p>Assinatura de teste: {contaPlano.billing_subscription.status === 'active' ? 'ativa' : contaPlano.billing_subscription.status === 'past_due' ? 'pagamento pendente' : contaPlano.billing_subscription.status === 'closed' ? 'encerrada' : 'cancelada'}.</p>
                    )}
                    {contaPlano.latest_cancellation?.reversal && (
                      <p><small>Cancelamento com data efetiva {formatarData(contaPlano.latest_cancellation.effective_date)} revertido em {new Date(contaPlano.latest_cancellation.reversal.reversed_at).toLocaleString('pt-BR')} pela confirmação de teste; mudanças de plano já canceladas não voltam automaticamente.</small></p>
                    )}
                    {mudancaPlanoAgendada && (
                      <section className="mudanca-plano" aria-label="Mudança de plano agendada">
                        <p><strong>Mudança agendada:</strong> {mudancaPlanoAgendada.from_plan_key} → {mudancaPlanoAgendada.to_plan_key} em {formatarData(mudancaPlanoAgendada.effective_period_start)} · {(mudancaPlanoAgendada.to_amount_minor / 100).toLocaleString('pt-BR', { style: 'currency', currency: mudancaPlanoAgendada.currency })} por ciclo.</p>
                        <p><small>Não há prorrateio nem cobrança imediata; o contrato atual permanece até a renovação de teste confirmada.</small></p>
                        <button type="button" disabled={mudancaPlanoOcupada !== ''} onClick={cancelarMudancaPlano}>{mudancaPlanoOcupada === 'cancelar' ? 'Cancelando…' : 'Cancelar mudança agendada'}</button>
                      </section>
                    )}
                    {!mudancaPlanoAgendada && contaPlano.latest_plan_change?.status === 'applied' && (
                      <p><small>Última mudança aplicada: {contaPlano.latest_plan_change.from_plan_key} → {contaPlano.latest_plan_change.to_plan_key} em {formatarData(contaPlano.latest_plan_change.effective_period_start)}; ela não pode ser desfeita retroativamente.</small></p>
                    )}
                    {!mudancaPlanoAgendada && contaPlano.billing_subscription?.status === 'active' && contaPlano.current && planoMudancaAlvo && planoMudancaAlvoKey && (
                      <section className="mudanca-plano" aria-label="Agendar mudança de plano">
                        {confirmarMudancaPlano === planoMudancaAlvoKey ? (
                          <>
                            <p><strong>Agendar {planoMudancaAlvo.display_name}</strong> para {formatarData(dataEfetivaMudanca)} · {planoMudancaAlvo.price.amount_minor !== null && planoMudancaAlvo.price.currency ? (planoMudancaAlvo.price.amount_minor / 100).toLocaleString('pt-BR', { style: 'currency', currency: planoMudancaAlvo.price.currency }) : 'preço indisponível'} por ciclo.</p>
                            <p><small>Sem prorrateio ou cobrança imediata. Em downgrade, projetos/integrações excedentes precisam ser escolhidos explicitamente antes; nada é removido automaticamente.</small></p>
                            <button id={`confirmar-mudanca-plano-${planoMudancaAlvoKey}`} type="button" disabled={mudancaPlanoOcupada !== '' || planoMudancaAlvo.price.amount_minor === null} onClick={() => agendarMudancaPlano(planoMudancaAlvoKey)}>{mudancaPlanoOcupada === planoMudancaAlvoKey ? 'Agendando…' : 'Confirmar mudança no próximo ciclo'}</button>
                            <button type="button" disabled={mudancaPlanoOcupada !== ''} onClick={() => setConfirmarMudancaPlano('')}>Manter plano atual</button>
                          </>
                        ) : <button type="button" disabled={mudancaPlanoOcupada !== ''} onClick={() => setConfirmarMudancaPlano(planoMudancaAlvoKey)}>Agendar mudança para {planoMudancaAlvo.display_name}</button>}
                      </section>
                    )}
                    {contaPlano.billing_subscription?.status === 'past_due' && (
                      <p role="status">A renovação do próximo período está pendente no provedor de teste; nenhum novo período foi concedido. O período já confirmado permanece até o fim.</p>
                    )}
                    {contaPlano.billing_subscription?.status === 'cancelled' && contaPlano.billing_subscription.cancel_effective_date && (
                      <>
                        <p>Renovação cancelada em modo teste; {contaPlano.billing_subscription.cancellation_reversal_available ? 'o acesso pago continua até' : 'o período pago terminou em'} {formatarData(contaPlano.billing_subscription.cancel_effective_date)}. Leitura, histórico e exportação permanecem após o fim.</p>
                        {reversaoCancelamentoPossivel && (
                          <div className="card-actions">
                            {confirmarReversaoCancelamento ? (
                              <>
                                <span>Reverter antes da data efetiva restaura a renovação no modo teste; mudanças de plano já canceladas não voltam automaticamente.</span>
                                <button id="confirmar-reversao-cancelamento" type="button" disabled={checkoutOcupado !== ''} onClick={reverterCancelamentoTeste}>{checkoutOcupado === 'reversao-cancelamento' ? 'Revertendo…' : 'Confirmar reversão'}</button>
                                <button type="button" disabled={checkoutOcupado !== ''} onClick={() => setConfirmarReversaoCancelamento(false)}>Manter cancelamento</button>
                              </>
                            ) : <button type="button" disabled={checkoutOcupado !== ''} onClick={() => setConfirmarReversaoCancelamento(true)}>Reverter cancelamento de teste</button>}
                          </div>
                        )}
                      </>
                    )}
                    {contaPlano.billing_subscription?.status === 'closed' && (
                      <p>Assinatura encerrada pelo provedor de teste{contaPlano.billing_subscription.closure_effective_date ? ` com vigência registrada em ${formatarData(contaPlano.billing_subscription.closure_effective_date)}` : ''}. Períodos, ajustes e histórico não foram reescritos; novas despesas pagas param na data efetiva. Reativar exige consentimento explícito e novo checkout; a assinatura encerrada não reabre. A retirada de prévias pode ser confirmada nesta conta quando houver sessões registradas; a retenção abaixo separa dados preservados, bytes de evidências e capacidades de acesso.</p>
                    )}
                    {contaPlano.retention_policy && (
                      <section className="retencao-conta" aria-label="Retenção de dados após cancelamento">
                        <p><strong>Cancelamento não é pedido de exclusão.</strong> Encerrar a renovação interrompe novas despesas pagas, mas preserva leitura, histórico, entregas, evidências e trilha comercial. A exclusão completa exige pedido separado e permanece indisponível neste piloto; nenhum botão de exclusão é apresentado aqui.</p>
                        <ul>
                          <li><small><strong>Bytes de evidências:</strong> cada objeto expira na data gravada quando foi criado, sem extensão ou redução retroativa por mudança/cancelamento do plano; depois da expiração os bytes são removidos. Agora: {contaPlano.retention_policy.evidence_object_bytes?.counts?.retained_until_object_deadline ?? 0} retido(s), {contaPlano.retention_policy.evidence_object_bytes?.counts?.expired_awaiting_delete ?? 0} aguardando remoção, {contaPlano.retention_policy.evidence_object_bytes?.counts?.deleted_after_expiry ?? 0} removido(s) após expiração.</small></li>
                          <li><small><strong>Prévias:</strong> o acesso expira ou pode ser retirado pelo dono; isso não apaga a entrega nem recolhe arquivos já recebidos.</small></li>
                          <li><small><strong>Histórico operacional e comercial:</strong> projetos, objetivos, clientes, entregas, contratos, períodos e ajustes permanecem preservados e auditáveis após cancelamento ou encerramento.</small></li>
                        </ul>
                      </section>
                    )}
                    {contaPlano.preview_access && ((contaPlano.preview_access.unrevoked_sessions ?? 0) > 0 || contaPlano.preview_access.latest_withdrawal) && (
                      <section className="retirada-previas" aria-label="Retirada de acesso a prévias">
                        {(contaPlano.preview_access.unrevoked_sessions ?? 0) > 0 ? (
                          <>
                            <p><strong>{contaPlano.preview_access.unrevoked_sessions} sessão(ões) de prévia sem revogação.</strong> A retirada interrompe novos acessos autorizados pelo servidor, sem apagar entregas, evidências ou histórico e sem prometer recolher arquivos já recebidos.</p>
                            {confirmarRetiradaPrevias ? (
                              <div className="card-actions">
                                <span>A retirada é auditada, imediata e não pode ser desfeita; dados contratuais permanecem preservados pela retenção vigente.</span>
                                <button id="confirmar-retirada-previas" type="button" disabled={checkoutOcupado !== ''} onClick={retirarAcessoPrevias}>{checkoutOcupado === 'retirada-previas' ? 'Retirando…' : 'Confirmar retirada de acesso'}</button>
                                <button type="button" disabled={checkoutOcupado !== ''} onClick={() => setConfirmarRetiradaPrevias(false)}>Manter acesso atual</button>
                              </div>
                            ) : (
                              <div className="card-actions">
                                <button type="button" disabled={checkoutOcupado !== ''} onClick={() => setConfirmarRetiradaPrevias(true)}>Retirar acesso às prévias</button>
                              </div>
                            )}
                          </>
                        ) : contaPlano.preview_access.latest_withdrawal ? (
                          <p role="status"><small>Acesso às prévias retirado em {new Date(contaPlano.preview_access.latest_withdrawal.created_at).toLocaleString('pt-BR')}; {contaPlano.preview_access.latest_withdrawal.revoked_now} sessão(ões) revogada(s), sem exclusão de dados.</small></p>
                        ) : null}
                        {erroRetiradaPrevias && <p className="erro" role="alert">{erroRetiradaPrevias}</p>}
                      </section>
                    )}
                    {contaPlano.reactivation?.required === true && (
                      <section className="reativacao-conta" aria-label="Consentimento de reativação">
                        <p><strong>Reativação por nova autorização.</strong> {contaPlano.reactivation.notice}</p>
                        {contaPlano.reactivation.active_consent ? (
                          <p role="status">Consentimento registrado até {new Date(contaPlano.reactivation.active_consent.expires_at).toLocaleString('pt-BR')}; ele será consumido por um único checkout de teste.</p>
                        ) : confirmarReativacao ? (
                          <>
                            <label htmlFor="consentimento-reativacao">
                              <input id="consentimento-reativacao" type="checkbox" checked={consentimentoReativacaoMarcado} onChange={(event) => setConsentimentoReativacaoMarcado(event.target.checked)} /> Entendo que a assinatura anterior não será reaberta e autorizo uma nova cobrança de teste.
                            </label>
                            <div className="card-actions">
                              <button type="button" disabled={!consentimentoReativacaoMarcado || checkoutOcupado !== ''} onClick={revalidarConsentimentoReativacao}>{checkoutOcupado === 'consentimento-reativacao' ? 'Registrando…' : 'Confirmar consentimento'}</button>
                              <button type="button" disabled={checkoutOcupado !== ''} onClick={() => { setConfirmarReativacao(false); setConsentimentoReativacaoMarcado(false); }}>Não reativar agora</button>
                            </div>
                          </>
                        ) : (
                          <button type="button" disabled={checkoutOcupado !== ''} onClick={() => setConfirmarReativacao(true)}>Revalidar consentimento para reativar</button>
                        )}
                      </section>
                    )}
                    {(contaPlano.payment_adjustments?.length ?? 0) > 0 && (
                      <details>
                        <summary>Ajustes de cobrança de teste</summary>
                        <ul>
                          {contaPlano.payment_adjustments!.map((ajuste) => (
                            <li key={`${ajuste.period_start}-${ajuste.amount_minor}-${ajuste.created_at}`}><small>Estorno de {(ajuste.amount_minor / 100).toLocaleString('pt-BR', { style: 'currency', currency: ajuste.currency })} no período iniciado em {formatarData(ajuste.period_start)}; não gera crédito retroativo de uso.</small></li>
                          ))}
                        </ul>
                      </details>
                    )}
                    {contaPlano.billing_subscription && !['cancelled', 'closed'].includes(contaPlano.billing_subscription.status) && contaPlano.current && (
                      <div className="card-actions">
                        {confirmarCancelamentoAssinatura ? (
                          <>
                            <span>Cancelar impede novas renovações; períodos já confirmados continuam até o fim.</span>
                            <button id="confirmar-cancelamento-assinatura" type="button" disabled={checkoutOcupado !== ''} onClick={cancelarAssinaturaTeste}>{checkoutOcupado === 'cancelamento' ? 'Cancelando…' : 'Confirmar cancelamento'}</button>
                            <button type="button" disabled={checkoutOcupado !== ''} onClick={() => setConfirmarCancelamentoAssinatura(false)}>Manter renovação</button>
                          </>
                        ) : <button type="button" disabled={checkoutOcupado !== ''} onClick={() => setConfirmarCancelamentoAssinatura(true)}>Cancelar renovação de teste</button>}
                      </div>
                    )}
                    {contaPlano.history.slice(0, 3).map((periodo) => (
                      <p key={`${periodo.provider_subscription_id || 'sem-assinatura'}-${periodo.period_start}-${periodo.plan_key}`}><small>{formatarData(periodo.period_start)}–{formatarData(periodo.period_end)}: {nomePeriodo(periodo)} v{periodo.catalog_version}, {rotuloPeriodoComercial(periodo, periodo.scheduled ? (periodo.period_kind === 'initial' ? 'início pago agendado' : 'renovação agendada') : rotuloEstadoPlano(periodo.access_state), periodo.closure_effective_date ?? contaPlano.billing_subscription?.closure_effective_date)}.</small></p>
                    ))}
                    {erroCheckout && !(contaPlano.latest_checkout && ['created', 'returned'].includes(contaPlano.latest_checkout.status)) && <p className="erro" role="alert">{erroCheckout}</p>}
                    {contaPlano.latest_checkout && ['created', 'returned'].includes(contaPlano.latest_checkout.status) && (
                      <section className="checkout-teste" aria-label="Checkout em modo teste">
                        <p ref={checkoutStatusRef} tabIndex={-1}><strong>Checkout de teste {contaPlano.latest_checkout.plan_key}</strong> · {(contaPlano.latest_checkout.amount_minor / 100).toLocaleString('pt-BR', { style: 'currency', currency: contaPlano.latest_checkout.currency })} · {contaPlano.latest_checkout.status === 'created' ? 'aguardando retorno' : 'processando; nenhum acesso concedido ainda'}.</p>
                        {contaPlano.latest_checkout.trial_conversion && <p><small>Conversão da avaliação: o primeiro período pago começa em {formatarData(contaPlano.latest_checkout.trial_conversion.trial_period_end)} se a avaliação ainda estiver vigente, ou na confirmação se ela já tiver terminado. Não há sobreposição de franquias. A cobrança de teste é confirmada no checkout.</small></p>}
                        {contaPlano.latest_checkout.status === 'created' && <button type="button" disabled={checkoutOcupado === 'retorno'} onClick={() => registrarRetornoCheckout(contaPlano.latest_checkout!.id)}>{checkoutOcupado === 'retorno' ? 'Registrando…' : 'Simular retorno do checkout'}</button>}
                        {erroCheckout && <p className="erro" role="alert">{erroCheckout}</p>}
                      </section>
                    )}
                    <details className="comparar-planos">
                      <summary>Comparar hipóteses de plano</summary>
                      {contaPlano.catalog.filter((plano) => plano.lifecycle_status === 'active').map((plano) => (
                        <article key={`${plano.plan_key}-${plano.version}`}>
                          <strong>{plano.display_name} v{plano.version}</strong>
                          <p>Preço de teste: {plano.price.amount_minor === null || !plano.price.currency ? 'não disponível' : (plano.price.amount_minor / 100).toLocaleString('pt-BR', { style: 'currency', currency: plano.price.currency })} · moeda {plano.currency} · cobrança {rotuloPeriodicidade(plano.periodicity)}.</p>
                          <p>{resumoLimitesCatalogo(plano)}; mensagens {plano.limits.message_units}; integrações {plano.limits.integration_units}.</p>
                          <p><small>Execução: {resumoConversaoCatalogo(plano)}.</small></p>
                          <p><small>Estimativa de uso: {resumoEstimativaUsoCatalogo(plano)}.</small></p>
                          <p><small>Custos externos: {resumoCustosExternosCatalogo(plano)}.</small></p>
                          <p><small>Cancelamento: leitura, histórico e exportação preservados; cobrança real indisponível neste piloto.</small></p>
                          {contaPlano.current && !avaliacaoConvertivel && <p><small>Já há período vigente; use a mudança programada exibida acima quando houver assinatura ativa.</small></p>}
                          {avaliacaoConvertivel && ['solo', 'pro'].includes(plano.plan_key) && <p><small>Conversão da avaliação: o período pago começa ao fim da avaliação em {formatarData(contaPlano.current!.period_end)}; se ela terminar antes da confirmação, começa na confirmação. Não há prorrateio nem sobreposição de franquias. A cobrança de teste é confirmada no checkout.</small></p>}
                          {['solo', 'pro'].includes(plano.plan_key) && contaPlano.billing_customer && reativacaoComercialPermitida && (!contaPlano.current || avaliacaoConvertivel) && !(contaPlano.latest_checkout && ['created', 'returned'].includes(contaPlano.latest_checkout.status)) && (
                            <button type="button" disabled={checkoutOcupado === plano.plan_key || !papeisComerciaisValidos()} onClick={() => criarCheckoutTeste(plano.plan_key as 'solo' | 'pro')}>{checkoutOcupado === plano.plan_key ? 'Criando…' : avaliacaoConvertivel ? `Converter avaliação para ${plano.display_name}` : 'Criar checkout de teste'}</button>
                          )}
                        </article>
                      ))}
                    </details>
                  </>
                )}
              </section>
              <button type="button" onClick={sair}>Sair</button>
            </>
          ) : <a className="login" href="/v1/auth/github/start?return_to=/">Entrar com GitHub</a>}
        </details>
      </header>

      <section className="statusline" aria-live="polite">
        <span className={`status status-${saude}`}>Serviço: {saude === 'pronto' || saude === 'expirado' ? 'pronto' : saude === 'erro' ? 'erro' : 'verificando'}</span>{'\u00A0·\u00A0'}
        {saude === 'expirado' && <span className="status status-expirado">Sessão: expirada ou revogada.</span>}
        <span className={`status rede-${reconexao}`}>Atualização: {reconexao === 'conectado' ? 'incremental ativa' : reconexao === 'reconectando' ? 'reconectando' : 'falha; nova tentativa automática'}</span>{'\u00A0·\u00A0'}
        {autenticado && <span className="contexto">Espaço: {sessao.workspace_name} · Cliente: {clientes.length ? `${clientes.length} registrado(s)` : 'interno'} · Projeto: {projetoAtivo?.name ?? 'nenhum'}</span>}
      </section>

      {!autenticado && sessao !== 'verificando' ? (
        <section className="panel onboarding">
          <h2>Comece com uma sessão individual</h2>
          <p>O painel é separado da prévia externa do cliente. Nenhum dado fictício é apresentado como atividade real.</p>
          <a className="primary" href="/v1/auth/github/start?return_to=/">Entrar com GitHub</a>
        </section>
      ) : autenticado && (
        <>
          <nav className="tabs" aria-label="Áreas principais">
            {areas.map((item) => <button key={item.id} type="button" aria-pressed={area === item.id} onClick={() => setArea(item.id)}>{item.titulo}</button>)}
          </nav>

          {area === 'conversa' && (
            <section className="panel grid-panel">
              <div className="conversa-col">
                <div className="sr-only" aria-live="polite">
                  {mensagens.length > 0 ? `Nova mensagem no histórico. ${mensagens[mensagens.length - 1].body}` : ''}
                </div>
                <h2>Conversa</h2>
                <p>Uma identidade, uma conversa. Mensagens são persistidas; controles internos do runtime não aparecem aqui.</p>
                <div className="mensagens" aria-label="Mensagens">
                  {mensagens.length === 0 && objetivos.length === 0 ? <div className="empty"><strong>Nenhuma atividade ainda.</strong><span>Use a criação guiada para registrar o primeiro objetivo real.</span></div> : null}
                  {mensagens.map((mensagem) => <article className="mensagem" key={mensagem.id}><strong>Você</strong><p>{mensagem.body}</p></article>)}
                  {objetivos.map((objetivo) => (
                    <React.Fragment key={objetivo.id}>
                      <BlocoEntrega objetivo={objetivo} projecao={projecoes[objetivo.id]} onTransicao={transicao} />
                      <SecaoPlanoObjetivo objetivo={objetivo} planos={planos[objetivo.id] ?? []} invocacoes={invocacoes[objetivo.id] ?? []} onMudou={() => carregar(true)} />
                      <SecaoDependenciasObjetivo objetivo={objetivo} objetivos={objetivos} dependencias={dependencias[objetivo.id]} projecoes={projecoes} ocupado={decisaoOcupada !== ''} onCriar={criarDependenciaObjetivo} />
                      <SecaoEvidenciasObjetivo manifestos={evidencias[objetivo.id] ?? []} ocupado={decisaoOcupada !== ''} onMudou={() => carregar(true)} />
                    </React.Fragment>
                  ))}
                </div>
                <form onSubmit={enviarMensagem} className="composer">
                  <label htmlFor="mensagem">Mensagem para o histórico</label>
                  <textarea id="mensagem" value={texto} onChange={(event) => setTexto(event.target.value)} rows={3} />
                  <button type="submit">Guardar mensagem</button>
                </form>
              </div>

              <form className="objetivo-form" onSubmit={criarObjetivo}>
                <h2>Primeiro objetivo guiado</h2>
                <label>Repositório/objetivo ativo
                  <select value={projetoAtivo?.id ?? ''} onChange={(event) => setActiveProjectId(event.target.value)}>
                    {!projetos.some((projeto) => projeto.plan_state === 'included') && <option value="">Nenhum projeto dentro da franquia</option>}
                    {projetos.map((projeto) => (
                      <option key={projeto.id} value={projeto.id} disabled={projeto.plan_state !== 'included'}>
                        {projeto.name}{projeto.plan_state === 'plan_limited' ? ' — fora da franquia do plano' : ''}
                      </option>
                    ))}
                  </select>
                </label>
                {projetos.length === 0 && <div className="empty"><strong>Nenhum repositório concedido.</strong><span>Instale a GitHub App e conceda apenas os repositórios necessários.</span><a href="/v1/integrations/github/install/start?return_to=/">Conectar GitHub App</a></div>}
                {instalacoes.some((item) => item.access_state !== 'active') && <p className="aviso">Há instalação pausada/revogada; fatos antigos não autorizam nova ação.</p>}
                <label>Título<input value={objetivoForm.title} onChange={(event) => setObjetivoForm({ ...objetivoForm, title: event.target.value })} /></label>
                <label>Pedido colado<textarea value={objetivoForm.request_text} onChange={(event) => setObjetivoForm({ ...objetivoForm, request_text: event.target.value })} rows={4} placeholder="Cole aqui o relato autorizado, sem dados desnecessários" /></label>
                <label>Resultado esperado<textarea value={objetivoForm.expected_outcome} onChange={(event) => setObjetivoForm({ ...objetivoForm, expected_outcome: event.target.value })} rows={2} /></label>
                <label>Cliente
                  <select value={objetivoForm.client_mode === 'existing' ? objetivoForm.client_id : objetivoForm.client_mode} onChange={(event) => {
                    const value = event.target.value;
                    if (value === 'internal' || value === 'new') {
                      setObjetivoForm({ ...objetivoForm, client_mode: value, client_id: '' });
                    } else {
                      setObjetivoForm({ ...objetivoForm, client_mode: 'existing', client_id: value });
                    }
                  }}>
                    <option value="internal">Caso interno, sem contato</option>
                    <option value="new">Novo cliente…</option>
                    {clientes.map((cliente) => <option key={cliente.id} value={cliente.id}>{cliente.display_name}</option>)}
                  </select>
                </label>
                {objetivoForm.client_mode === 'new' && (
                  <div className="duo">
                    <label>Nome do cliente<input value={objetivoForm.new_client_name} onChange={(event) => setObjetivoForm({ ...objetivoForm, new_client_name: event.target.value })} /></label>
                    <label>Contato (opcional; use nome e email juntos)<input value={objetivoForm.contact_name} onChange={(event) => setObjetivoForm({ ...objetivoForm, contact_name: event.target.value })} /></label>
                    <label>Email do contato<input type="email" value={objetivoForm.contact_email} onChange={(event) => setObjetivoForm({ ...objetivoForm, contact_email: event.target.value })} /></label>
                    <small>Para cadastrar contato, preencha nome e email; para omiti-lo, deixe ambos vazios.</small>
                  </div>
                )}
                <label>PRs ligados ao critério (opcional)<input value={objetivoForm.pr_numbers} onChange={(event) => setObjetivoForm({ ...objetivoForm, pr_numbers: event.target.value })} placeholder="11, 12" /></label>
                <label>Ação permitida<input value={objetivoForm.action} onChange={(event) => setObjetivoForm({ ...objetivoForm, action: event.target.value })} /></label>
                <label>Critério de sucesso<textarea value={objetivoForm.success_condition} onChange={(event) => setObjetivoForm({ ...objetivoForm, success_condition: event.target.value })} rows={3} /></label>
                <div className="duo">
                  <label>Check esperado (opcional)<input value={objetivoForm.check_name} onChange={(event) => setObjetivoForm({ ...objetivoForm, check_name: event.target.value })} placeholder="validacao-tecnica" /></label>
                  <label>SHA explícito<input value={objetivoForm.sha} onChange={(event) => setObjetivoForm({ ...objetivoForm, sha: event.target.value })} placeholder={projetoAtivo?.head_sha ?? 'sha da revisão'} /></label>
                </div>
                <div className="duo">
                  <label>Orçamento (unidades)<input type="number" min="0" value={objetivoForm.budget_amount} onChange={(event) => setObjetivoForm({ ...objetivoForm, budget_amount: Number(event.target.value) })} /></label>
                  <label>Prioridade<input type="number" min="1" value={objetivoForm.priority} onChange={(event) => setObjetivoForm({ ...objetivoForm, priority: Number(event.target.value) })} /></label>
                </div>
                <div className="criterio-revisao">
                  <strong>Critério antes de ativar</strong>
                  <p>{objetivoForm.success_condition || 'Descreva a prova esperada antes de criar o objetivo.'}</p>
                  {objetivoForm.expected_outcome && <p>Resultado combinado: {objetivoForm.expected_outcome}</p>}
                  {objetivoForm.pr_numbers && <p>PRs vinculados: {objetivoForm.pr_numbers}</p>}
                  {objetivoForm.check_name && <p>Retomada somente pelo check {objetivoForm.check_name} no SHA {objetivoForm.sha || 'não informado'}.</p>}
                </div>
                <button className="primary" type="submit" disabled={!criterioVisivel}>Ativar objetivo</button>
              </form>
            </section>
          )}

          {area === 'projetos' && (
            <section className="panel">
              <h2>Projetos</h2>
              <p>Status, origem, próximo passo e fatos preservados. Dados revogados permanecem marcados como obsoletos no servidor.</p>
              <SecaoPrioridadeObjetivos priorizacao={priorizacao} />
              <div className="cards">
                {instalacoes.map((instalacao) => (
                  <article className="card" key={`instalacao-${instalacao.id}`}>
                    <header><h3>Instalação {instalacao.external_id}</h3><span>{instalacao.access_state} · {instalacao.plan_state === 'plan_limited' ? 'fora da franquia' : 'incluída no plano'}</span></header>
                    <dl>
                      <div><dt>Conta</dt><dd>{instalacao.account_login || 'não informada'}</dd></div>
                      <div><dt>Repositórios concedidos</dt><dd>{instalacao.repositories}</dd></div>
                      <div><dt>Franquia</dt><dd>{instalacao.plan_state === 'plan_limited' ? 'excedente; projetos desta origem não podem ser incluídos' : 'dentro do limite de integrações'}</dd></div>
                    </dl>
                    {erroEscolhaIntegracao?.installationId === instalacao.id && <p className="erro" role="alert">{erroEscolhaIntegracao.message}</p>}
                    <div className="card-actions">
                      {instalacao.plan_state === 'included' ? (
                        confirmarExclusaoIntegracao === instalacao.id ? (
                          <>
                            <span>Remover a integração também impede novos objetivos nos projetos dependentes.</span>
                            <button id={`confirmar-remocao-integracao-${instalacao.id}`} type="button" disabled={escolhaPlanoOcupada !== ''} onClick={() => escolherPlanoIntegracao(instalacao, false)}>{escolhaPlanoOcupada === `${instalacao.id}:exclude` ? 'Removendo…' : 'Confirmar remoção'}</button>
                            <button type="button" disabled={escolhaPlanoOcupada !== ''} onClick={() => setConfirmarExclusaoIntegracao('')}>Cancelar</button>
                          </>
                        ) : <button type="button" disabled={escolhaPlanoOcupada !== '' || instalacao.access_state !== 'active'} onClick={() => setConfirmarExclusaoIntegracao(instalacao.id)}>Remover da franquia</button>
                      ) : (
                        <button type="button" disabled={escolhaPlanoOcupada !== '' || instalacao.access_state !== 'active'} onClick={() => escolherPlanoIntegracao(instalacao, true)}>{escolhaPlanoOcupada === `${instalacao.id}:include` ? 'Incluindo…' : 'Incluir na franquia'}</button>
                      )}
                    </div>
                  </article>
                ))}
                {projetos.length === 0 && <div className="empty"><strong>Nenhum projeto vinculado.</strong><span>Conecte uma instalação e conceda um repositório para começar.</span></div>}
                {projetos.map((projeto) => {
                  const resumo = resumos[projeto.id]?.evaluation;
                  const ligados = objetivos.filter((objetivo) => objetivo.project_id === projeto.id && ['waiting_event', 'paused', 'waiting_decision'].includes(objetivo.state));
                  return (
                    <article className="card" key={projeto.id}>
                      <header><h3>{projeto.name}</h3><span>{projeto.status} · {projeto.sync_state} · {projeto.plan_state === 'plan_limited' ? 'fora da franquia' : 'incluído no plano'}</span></header>
                      <dl>
                        <div><dt>Origem</dt><dd>{projeto.provider} · instalação {projeto.installation_external_id}</dd></div>
                        <div><dt>HEAD</dt><dd>{projeto.head_sha ?? 'desconhecido'} em {projeto.default_branch}</dd></div>
                        <div><dt>Franquia do plano</dt><dd>{projeto.plan_state === 'plan_limited' ? 'excedente; novos objetivos bloqueados' : 'dentro do limite'}</dd></div>
                        <div><dt>Fatos ativos</dt><dd>{projeto.active_facts}</dd></div>
                        <div><dt>Próximo passo</dt><dd>{resumo?.next_action ?? 'aguardando projeção'}</dd></div>
                      </dl>
                      {resumo?.missing?.length ? <p className="aviso">Falta: {resumo.missing.join(', ')}</p> : null}
                      {erroEscolhaPlano?.projectId === projeto.id && <p className="erro" role="alert">{erroEscolhaPlano.message}</p>}
                      <div className="card-actions">
                        {projeto.plan_state === 'included' ? (
                          <>
                            <button type="button" onClick={() => setActiveProjectId(projeto.id)}>Usar como projeto ativo</button>
                            {confirmarExclusaoPlano === projeto.id ? (
                              <>
                                <span>Remover este projeto libera uma vaga, mas novos objetivos nele ficam bloqueados.</span>
                                <button id={`confirmar-remocao-projeto-${projeto.id}`} type="button" disabled={escolhaPlanoOcupada !== ''} onClick={() => escolherPlanoProjeto(projeto, false)}>
                                  {escolhaPlanoOcupada === `${projeto.id}:exclude` ? 'Removendo…' : 'Confirmar remoção'}
                                </button>
                                <button type="button" disabled={escolhaPlanoOcupada !== ''} onClick={() => setConfirmarExclusaoPlano('')}>Cancelar</button>
                              </>
                            ) : (
                              <button type="button" disabled={escolhaPlanoOcupada !== ''} onClick={() => setConfirmarExclusaoPlano(projeto.id)}>Remover da franquia</button>
                            )}
                          </>
                        ) : (
                          <>
                            <span>Excedente do plano; novos objetivos ficam bloqueados.</span>
                            <button type="button" disabled={escolhaPlanoOcupada !== ''} onClick={() => escolherPlanoProjeto(projeto, true)}>
                              {escolhaPlanoOcupada === `${projeto.id}:include` ? 'Incluindo…' : 'Incluir na franquia'}
                            </button>
                          </>
                        )}
                        {ligados.slice(0, 1).map((objetivo) => (
                          <span key={objetivo.id}>
                            Objetivo ligado: {objetivo.state}
                            {objetivo.state !== 'paused' ? <button type="button" onClick={() => transicao(objetivo, 'pause')}>Pausar</button> : null}
                          </span>
                        ))}
                      </div>
                    </article>
                  );
                })}
              </div>
            </section>
          )}

          {area === 'decisoes' && (
            <section className="panel">
              <h2>Decisões</h2>
              <p>Somente escolhas que exigem escopo, custo ou permissão. Decisões de escopo não autorizam envio; decisões de envio valem somente para o destinatário, texto, mídia, ambiente e validade exibidos e não são aceite do cliente.</p>
              <SecaoRotinasNotificacoes preferencias={preferencias} rotinas={rotinas} notificacoes={notificacoes} ocupado={decisaoOcupada !== ''} onSalvarPreferencias={salvarPreferenciasNotificacao} onCriarRotina={criarRotinaAgente} onAcaoRotina={acaoRotinaAgente} />
              <FormularioEnvioTeste objetivos={objetivos} clientes={clientes} ocupado={decisaoOcupada !== ''} erro={erroEnvioTeste} onCriar={criarDecisaoEnvio} />
              {decisoesHumanas.length > 0 && (
                <div className="cards">
                  {decisoesHumanas.map((decisao) => (
                    <CartaoDecisaoHumana key={decisao.id} decisao={decisao} ocupado={decisaoOcupada} erro={errosDecisao[decisao.id] ?? ''} onResponder={responderDecisao} onSalvarRegra={salvarRegraDecisao} />
                  ))}
                </div>
              )}
              {objetivosEmDecisao.length === 0 && decisoesHumanas.length === 0 ? <div className="empty"><strong>Nenhuma decisão pendente.</strong><span>O estado vazio é real; novas decisões aparecem na atualização incremental.</span></div> : objetivosEmDecisao.length > 0 && (
                <div className="cards">
                  {objetivosEmDecisao.map((objetivo) => (
                    <article className="card" key={objetivo.id}>
                      <header><h3>{objetivo.title}</h3><span>{objetivo.state} · versão {objetivo.version}</span></header>
                      <p>Orçamento {objetivo.budget_amount} {objetivo.budget_currency} · prioridade {objetivo.priority}</p>
                      {custos[objetivo.id] && (
                        <dl className="custos">
                          <div><dt>Objetivo</dt><dd>{custos[objetivo.id].goal.used} usado · {custos[objetivo.id].goal.reserved} reservado · {custos[objetivo.id].goal.available} disponível</dd></div>
                          <div><dt>Espaço no mês</dt><dd>{custos[objetivo.id].period.workspace_used} usado · {custos[objetivo.id].period.workspace_reserved} reservado · {custos[objetivo.id].period.workspace_available} disponível de {custos[objetivo.id].period.workspace_limit}</dd></div>
                        </dl>
                      )}
                      <div className="card-actions">
                        {objetivo.state === 'paused' && <button type="button" onClick={() => transicao(objetivo, 'resume')}>Retomar</button>}
                        {objetivo.state !== 'cancelled' && <button type="button" className="danger" onClick={() => transicao(objetivo, 'cancel')}>Cancelar objetivo</button>}
                      </div>
                    </article>
                  ))}
                </div>
              )}
            </section>
          )}
          {erroAcao && <p className="erro" role="alert">{erroAcao}</p>}
        </>
      )}
    </main>
  );
}

function Raiz() {
  const portalToken = new URLSearchParams(window.location.search).get('portal_token');
  if (portalToken) return <PortalCobrancaTeste token={portalToken} />;
  return <App />;
}

createRoot(document.getElementById('root')!).render(
  <React.StrictMode>
    <Raiz />
  </React.StrictMode>,
);
