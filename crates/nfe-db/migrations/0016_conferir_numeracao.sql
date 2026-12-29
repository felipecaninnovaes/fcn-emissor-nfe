-- Marca de conferência da numeração (spec 0021, R6, R7; ADR 0015): a empresa importada de outra
-- máquina não emite até o operador confirmar a série e o próximo número. As empresas gravadas
-- ficam sem a marca.
ALTER TABLE empresa ADD COLUMN conferir_numeracao INTEGER NOT NULL DEFAULT 0;
