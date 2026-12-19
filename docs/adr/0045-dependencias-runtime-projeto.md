# ADR 0045: fixar manifesto de dependências do runtime de projeto

## Estado

Aceito em modo teste na fatia F24/R16 de dependências autorizadas do runtime.

## Contexto

A rootfs de projeto já fixava Node, Playwright, Chromium headless, ffmpeg, fontes e bibliotecas de sistema por fonte/digest, mas a execução não declarava quais dependências de runtime o pacote esperava. A versão efetiva ficava implícita no builder e uma divergência entre catálogo e imagem poderia ser descoberta tarde demais, depois do efeito e da cobrança. Também não havia uma representação imutável e auditável ligando pacote, dependências, fonte autorizada e resultado.

## Decisão

1. `scripts/project-runtime-dependencies.json` é a fonte canônica das dependências de runtime atualmente suportadas. Cada entrada fixa nome, versão/revisão, origem HTTPS e SHA-256 do artefato de entrada. O builder da rootfs consome esse mesmo catálogo em vez de repetir versões/digests no script.
2. O pacote de `project.test_run` pode declarar `dependencies` somente com entradas exatas desse catálogo e `source=project_runtime_rootfs`. A API rejeita nome desconhecido, versão divergente, fonte diferente, duplicidade, mais de oito entradas ou uso fora de `node22_script` com `invalid_execution_dependencies`, antes de persistir intenção, reservar efeito ou enfileirar microVM.
3. A migração 0060 é aditiva, preenche pacotes antigos com lista vazia e mantém o manifesto imutável sob a mesma fronteira do pacote. O hash de idempotência passa a incluir as dependências para novas intenções. Repetições de intenções antigas continuam reconciliando pelos hashes históricos sem `commands`/`dependencies` e da fase com pipeline sem `dependencies`.
4. O manifesto da fonte e o resultado operacional incluem nome, versão, origem e SHA-256 das entradas declaradas. O orquestrador revalida o catálogo persistido e, antes de criar microVM ou cobrar, compara as versões declaradas com `project-runtime.ext4.runtime-manifest.json`, sidecar gerado no build da rootfs. Divergência ou ausência do sidecar falha como `invalid_execution_contract` antes do efeito e libera a reserva.
5. Nesta fatia as dependências são as versões já pré-instaladas e assinadas/fixadas da rootfs. A prova executada dentro da microVM lê `/opt/fio/runtime-manifest.json` e confirma Node, Playwright, Chromium, ffmpeg e fontes. O resultado/artefato sanitizado registra essas versões.

## Alternativas consideradas

- **Aceitar manifesto arbitrário de pacotes npm.** Rejeitado nesta fatia porque exige transporte maior, cache/fechamento de dependências, instalação offline e tratamento de scripts de ciclo de vida. Será fatia posterior; não é simulado aqui.
- **Permitir `node_modules` vendored no pacote.** Rejeitado porque a origem seria apenas o uploader e não uma fonte autorizada independente; o convidado continua rejeitando `node_modules` no payload.
- **Confiar apenas na rootfs digestada.** Rejeitado porque o digest prova integridade da imagem, mas não torna explícita nem validável a intenção de versão por dependência.
- **Validar somente dentro do script de teste.** Rejeitado porque o usuário poderia omitir a verificação; o orquestrador precisa falhar antes do efeito quando catálogo e imagem divergem.

## Medições e verificação esperada

`./scripts/test_project_execution_integration.sh` deve comprovar em PostgreSQL/Firecracker/KVM reais que:

- a API aceita e persiste as cinco dependências fixadas de runtime com origem/SHA-256;
- versão fora do catálogo retorna 400 `invalid_execution_dependencies` sem criar execução;
- a pipeline executada na microVM lê as versões efetivas do manifesto e produz artefato sanitizado com esses valores;
- uma divergência introduzida no sidecar da rootfs faz a execução terminar `failed_before_effect`/`invalid_execution_contract`, libera a reserva, não cria custo e não altera o total já liquidado;
- regressões de pipeline, custo único, cancelamento, recuperação, artefatos e isolamento continuam passando.

## Limite desta fatia

Não há gerenciador de dependências do projeto, `package-lock`, cache offline, pacotes npm arbitrários, dependências transitivas, links de binários ou scripts de ciclo de vida. O manifesto cobre somente o runtime pré-instalado na rootfs e bibliotecas de sistema continuam no manifesto Ubuntu do ADR 0043. A importação autorizada inicial de repositório foi complementada pelo ADR 0047. Separação física/capacidade medida do executor continua pendente.

## Reversão

A migração é aditiva e não reescreve resultados históricos. Para reverter, deixar de aceitar `dependencies` em novas intenções e ignorar o sidecar em nova revisão, sem apagar pacotes, execuções, recibos, evidências ou custos já persistidos.
