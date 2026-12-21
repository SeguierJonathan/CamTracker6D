//! Certains jeux n'activent le head tracking que si un processus `TrackIR.exe` existe.
//! Celui-ci ne fait rien : il attend la fermeture de son entrée standard, c'est-à-dire
//! l'arrêt de CamTracker6D (même en cas de plantage), puis se termine.
#![windows_subsystem = "windows"]

fn main() {
    let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
}
