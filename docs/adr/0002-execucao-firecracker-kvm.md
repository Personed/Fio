# ADR 0002 · Execução isolada com Firecracker e KVM

**16 de dezembro de 2026 · Decisão arquitetural prioritária.**

## Decisão

O Fio executará o runtime ativo do agente e o código dos projetos exclusivamente dentro de microVMs Firecracker sobre KVM. Cada execução ativa recebe uma microVM exclusiva, descartável e isolada, com filesystem próprio e limites explícitos de CPU, memória, disco, processos, rede e tempo. O serviço central continua responsável por autorização, persistência, cobrança, política, auditoria e orquestração.

Docker, Docker Compose, Docker Engine, contêineres compartilhados e Kubernetes não fazem parte do caminho de desenvolvimento, teste ou produção do produto. Também não existe fallback para executar código de clientes diretamente no host: quando KVM, Firecracker ou a capacidade de virtualização estiver indisponível, o trabalho fica bloqueado com causa persistida e evidência operacional.

## Arquitetura

1. O plano de controle roda fora das microVMs e nunca entrega credenciais permanentes, sessões de banco, segredos da plataforma ou tokens duradouros aos convidados.
2. Um orquestrador próprio em Rust cria, configura, acompanha, cancela e destrói microVMs por meio do Firecracker **obrigatoriamente encapsulado pelo jailer da mesma versão** e de sua API em socket Unix privado. O processo de orquestração precisa de root ou capacidades equivalentes para criar o jail e os cgroups; a microVM resultante perde privilégios para um UID/GID sem conta interativa.
3. Cada trabalho recebe kernel, rootfs efêmera, disco de trabalho e identidade próprios. O sistema convidado contém somente o runtime mínimo do agente, ferramentas permitidas e credenciais curtas vinculadas àquele trabalho.
4. A comunicação usa um canal autenticado e versionado, inicialmente console/vsock ou par de rede isolado conforme a capacidade medida. Nenhum volume ou socket do host é compartilhado com o convidado.
5. Rede fica bloqueada por padrão. Quando uma política autorizar egresso, o tráfego sai por namespaces/interfaces tap exclusivas com regras de roteamento e filtragem por trabalho, preferencialmente mediado por proxy de saída auditável.
6. O orquestrador admite trabalhos sob demanda, encerra microVMs ociosas, impõe lease e timeout, reconcilia órfãos após reinício e registra recibo de destruição.
7. Recuperação de contexto usa estado persistido e artefatos assinados do trabalho. Snapshots de memória podem ser avaliados como otimização, mas não substituem a capacidade de reconstruir uma execução a partir da revisão, do pacote e dos fatos autorizados.

## Consequências

- F23 passa a definir também o contrato interno entre plano de controle, orquestrador e agente convidado.
- F24 precisa implementar o orquestrador Firecracker/Jailer real ou manter o fluxo bloqueado; adaptadores falsos servem somente para testes de contrato e nunca comprovam isolamento.
- F06 e F40 medem inicialização, memória por microVM, concorrência, densidade, tempo de cancelamento, destruição, custo e comportamento sob falta de KVM.
- O ambiente local precisa usar PostgreSQL instalado no sistema ou outra dependência não containerizada. Testes que exigem KVM são separados dos testes portáteis e falham explicitamente quando o recurso não existe.
- A capacidade por assinante não pode ser estimada sem medir o custo fixo de cada microVM e do runtime do agente.

## Critérios de medição iniciais

Publicar por perfil de máquina, kernel, rootfs e versão do Firecracker:

- tempo p50/p95/p99 até microVM pronta e até primeiro comando;
- memória incremental por microVM ociosa e sob carga, além de UID/GID efetivo e limites cgroup v2 de CPU, memória e processos;
- número máximo de microVMs simultâneas com margem de 20%;
- latência e throughput do canal de controle;
- tempo de cancelamento, destruição e recuperação de órfãos;
- prova de que filesystem, processos, credenciais e tráfego não atravessam espaços;
- custo de infraestrutura por execução concluída, incluindo falhas e ociosidade.

## Alternativas rejeitadas

- **Executar no host**: rejeitado porque expõe credenciais, dados e vizinhos a código de cliente.
- **Contêineres Docker/Kubernetes**: rejeitado porque o requisito do produto proíbe essa dependência e porque contêiner não é a fronteira de isolamento desejada para código multi-inquilino.
- **Executor gerenciado opaco**: pode ser comparado no futuro, mas não substitui o controle próprio exigido para limites, evidências e recuperação.
