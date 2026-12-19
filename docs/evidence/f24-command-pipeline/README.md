# F24 — pipeline de comandos em uma microVM exclusiva

Escopo: fatia operacional de F24/R16 que executa até quatro comandos sequenciais contratados na mesma microVM Firecracker/KVM descartável, compartilhando somente `/work` efêmero e parando na primeira falha/timeout.

Ambiente da prova: PostgreSQL real local, `/dev/kvm` real, jailer Firecracker, rede `default_deny`, sem fallback no host. A rootfs de projeto usada na rodada final tem SHA-256 `e835e76891e237cb40d5d3b42131f2b6e4e050948305c0f4cac2595d4541dcc4`; o digest da imagem ext4 não é promessa de reprodução bit a bit porque metadados do filesystem variam.

## Arquivos

- `direct-runtime-pipeline.json`: três comandos Node executados em sequência na mesma microVM. `prepare.js` e `test.js` saíram com código 0; `report.js` usou o código sintético 53 da sonda para identificação, produziu `intermediate.json` e `pipeline-report.json`, e a microVM foi destruída.
- `direct-runtime-pipeline-failure.json`: `prepare.js` saiu com código 0, `fail.js` saiu com código 7 e `never.js` não executou nem produziu artefato.
- `direct-runtime-pipeline-timeout.json`: o prazo de parede foi total da pipeline. `wait.js` concluiu, `slow.js` estourou o tempo restante e `after.js` não executou nem produziu artefato.
- `operational-pipeline-response.json`: resposta real da execução operacional persistida em PostgreSQL. A pipeline `prepare.js` → `test.js` → `report.js` compartilhou `/work`, registrou resultado separado por comando, observou `network_error` na tentativa de rede, cobrou 1 crédito pela microVM e importou `report.json`/`result.json` em F26 enquanto bloqueou `secret.txt` antes do armazenamento.
- `resumo.json`: consolidação sanitizada dos números e asserções acima.

## Resultado final da rodada

- Pipeline direta KVM: 3 comandos, boot de configuração em 47 ms, total de 1598 ms, artefatos finais presentes e microVM descartada.
- Parada por falha: somente 2 comandos executados, agregado com código 7, sem `never.txt`.
- Prazo total: somente 2 comandos executados, segundo comando com timeout, sem `after-timeout.txt`.
- Integração operacional: resultado `passed`, 3 comandos com saídas separadas, `shared_workdir=/work`, `stop_on_failure=true`, custo único de 1 crédito e microVM descartada.
- Validação de API: pipeline divergente dos campos legados e pipeline acima de quatro comandos foram rejeitadas com `invalid_execution_pipeline` antes de criar efeito.
- Importação F26: 2 artefatos importados e 1 artefato com segredo sintético rejeitado antes do armazenamento.

## Limitações explícitas

A pipeline é somente sequencial, sem paralelismo, condicionais, retomada intermediária ou cache. Não há manifesto de dependências autorizadas do projeto, importação real de repositório nem separação física do executor nesta fatia. O orçamento de CPU agregado é reforçado pelo cgroup da microVM, mas a repartição entre comandos usa consumo de processos filhos encerrados e não é contador perfeito de descendentes maliciosos.
